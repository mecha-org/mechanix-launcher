//! The sending device as the dialog shows it: its address at once, from
//! obexd's session, then its name and icon from bluetoothd.
//!
//! obexd gives only the address, and bluetoothd's device path names its
//! adapter too, so the device is found among bluetoothd's objects
//! (`GetManagedObjects`) by its `Address`. A device not found, or a read
//! that fails or comes back after its push ended, leaves the address.

use std::collections::HashMap;

use mecha_wayland::prelude::*;

use super::agent;
use super::interface::{BLUEZ, DEVICE_IFACE, OBJECT_MANAGER};
use crate::signals::DeviceInfo;

/// bluetoothd's objects: path to interface to properties.
type Objects = HashMap<ObjectPath, HashMap<String, PropMap>>;

/// `GetManagedObjects` calls in flight: the push each is for, and the
/// address looked for.
struct Lookups {
    bus: BusId,
    calls: Vec<(CallId, u64, String)>,
}
impl Resource for Lookups {}

/// Look devices up on `bus`: the system bus, where bluetoothd is.
pub(crate) fn install(app: &mut App, bus: BusId) {
    if app.has_resource::<Lookups>() {
        return;
    }
    app.insert_resource(Lookups {
        bus,
        calls: Vec::new(),
    });
    app.system(on_reply).system(on_disconnect);
}

/// What the address says until bluetoothd names the device.
pub(crate) fn from_address(address: String) -> DeviceInfo {
    DeviceInfo {
        name: address.clone(),
        address,
        icon: None,
    }
}

/// Find push `id`'s device, by `address`, among bluetoothd's.
pub(crate) fn read(app: &mut App, id: u64, address: &str) {
    let bus = app.resource::<Lookups>().bus;
    let call = {
        let mut dbus = app.resource_mut::<DBus>();
        let Some(mut b) = dbus.bus(bus) else {
            return;
        };
        b.send(MethodCall::new(
            BLUEZ,
            "/",
            OBJECT_MANAGER,
            "GetManagedObjects",
        ))
    };
    app.resource_mut::<Lookups>()
        .calls
        .push((call, id, address.to_owned()));
}

/// The properties of the device with `address`, if bluetoothd has it.
fn find<'a>(objects: &'a Objects, address: &str) -> Option<&'a PropMap> {
    objects.values().filter_map(|o| o.get(DEVICE_IFACE)).find(|p| {
        matches!(p.get_as::<String>("Address"), Some(Ok(a)) if a.eq_ignore_ascii_case(address))
    })
}

/// `device` with what its properties say.
pub(crate) fn with_properties(mut device: DeviceInfo, props: &PropMap) -> DeviceInfo {
    let text = |key| match props.get_as::<String>(key) {
        Some(Ok(s)) if !s.trim().is_empty() => Some(s),
        _ => None,
    };
    // bluetoothd's Alias falls back to the address, dash-separated.
    let unnamed = device.address.replace(':', "-");
    if let Some(name) = text("Alias")
        .filter(|a| *a != unnamed && *a != device.address)
        .or_else(|| text("Name"))
    {
        device.name = name;
    }
    device.icon = text("Icon");
    device
}

fn on_reply(app: &mut App, e: &MethodReply) {
    let (id, address) = {
        let mut lookups = app.resource_mut::<Lookups>();
        let Some(i) = lookups.calls.iter().position(|(c, ..)| *c == e.call) else {
            return;
        };
        let (_, id, address) = lookups.calls.remove(i);
        (id, address)
    };
    let objects = match &e.result {
        Ok(msg) => match msg.body::<(Objects,)>() {
            Ok((objects,)) => objects,
            Err(error) => {
                tracing::warn!("obex: bluetoothd's devices: bad reply: {error:?}");
                return;
            }
        },
        Err(error) => {
            tracing::warn!("obex: reading bluetoothd's devices: {error:?}");
            return;
        }
    };
    let Some(props) = find(&objects, &address) else {
        tracing::info!("obex: bluetoothd does not know {address}");
        return;
    };
    agent::update_device(app, id, |device| with_properties(device, props));
}

fn on_disconnect(app: &mut App, e: &BusDisconnected) {
    let mut lookups = app.resource_mut::<Lookups>();
    if lookups.bus == e.bus {
        lookups.calls.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: &str = "AA:BB:CC:DD:EE:FF";

    fn props(pairs: &[(&str, &str)]) -> PropMap {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Value::Str((*v).to_owned())))
            .collect()
    }

    fn phone() -> DeviceInfo {
        from_address(ADDRESS.into())
    }

    #[test]
    fn the_address_names_it_at_first() {
        let info = phone();
        assert_eq!(info.name, ADDRESS);
        assert_eq!(info.address, ADDRESS);
        assert_eq!(info.icon, None);
    }

    #[test]
    fn the_alias_names_the_device() {
        let info = with_properties(
            phone(),
            &props(&[("Alias", "My Pixel"), ("Name", "Pixel 9"), ("Icon", "phone")]),
        );
        assert_eq!(info.name, "My Pixel");
        assert_eq!(info.icon.as_deref(), Some("phone"));
        assert_eq!(info.address, ADDRESS);
    }

    #[test]
    fn an_alias_that_is_only_the_address_falls_back_to_the_name() {
        let info = with_properties(
            phone(),
            &props(&[("Alias", "AA-BB-CC-DD-EE-FF"), ("Name", "Pixel 9")]),
        );
        assert_eq!(info.name, "Pixel 9");
    }

    #[test]
    fn the_device_is_found_by_its_address() {
        let objects = Objects::from([
            (
                ObjectPath::from("/org/bluez/hci0"),
                HashMap::from([(
                    "org.bluez.Adapter1".to_owned(),
                    props(&[("Address", "00:11:22:33:44:55")]),
                )]),
            ),
            (
                ObjectPath::from("/org/bluez/hci0/dev_11_22_33_44_55_66"),
                HashMap::from([(
                    DEVICE_IFACE.to_owned(),
                    props(&[("Address", "11:22:33:44:55:66"), ("Alias", "Watch")]),
                )]),
            ),
            (
                ObjectPath::from("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF"),
                HashMap::from([(
                    DEVICE_IFACE.to_owned(),
                    props(&[("Address", ADDRESS), ("Alias", "Pixel 9")]),
                )]),
            ),
        ]);
        let found = find(&objects, "aa:bb:cc:dd:ee:ff").unwrap();
        assert_eq!(found.get_as::<String>("Alias").unwrap().unwrap(), "Pixel 9");
        assert!(find(&objects, "00:11:22:33:44:55").is_none());
    }
}
