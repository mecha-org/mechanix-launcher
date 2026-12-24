use mecha_wayland::dbus::{Decode, Type};
use mecha_wayland::prelude::*;
use std::collections::HashMap;

mod events;

mod trace;
use trace::wifi_trace;

pub use events::{APUpdate, StateUpdate, WifiConnection, WifiConnectionChanged, WifiState};

/// Request a change to NetworkManager's software Wi-Fi switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetWifiEnabled(pub bool);
impl Signal for SetWifiEnabled {}

const NM: &str = "org.freedesktop.NetworkManager";
const NM_MAIN_OBJ: &str = "/org/freedesktop/NetworkManager";
const NM_DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const NM_WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const NM_ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";

// enum
mod nm_device_type {
    type EType = u32;
    // const UNKNOWN: EType = 0;
    pub(super) const WIFI: EType = 2;
}

mod nm_device_state {
    type EType = u32;
    pub(super) const UNKNOWN: EType = 0;
    pub(super) const UNMANAGED: EType = 10;
    pub(super) const UNAVAILABLE: EType = 20;
    pub(super) const PREPARE: EType = 40;
    pub(super) const CONFIG: EType = 50;
    pub(super) const NEED_AUTH: EType = 60;
    pub(super) const IP_CONFIG: EType = 70;
    pub(super) const IP_CHECK: EType = 80;
    pub(super) const SECONDARIES: EType = 90;
    pub(super) const FAILED: EType = 120;
    /// has a local or global network connection
    pub(super) const ACTIVE: EType = 100;
    /// in the process of disconnecting from a network connection
    pub(super) const DEACTIVATING: EType = 110;
    /// disconnected and can connect to another network
    pub(super) const DISCONNECTED: EType = 30;
}

enum CallType {
    GetAll, // GetAll on NM_MAIN_OBJ
    /// GetAll on ObjectPath of a a device
    /// Use to determine ActiveConnection and DeviceType
    DeviceProperties(ObjectPath),
    /// Get ActiveAccessPoint of a device described by ObjectPath
    /// This is only called once a WifiDevice is confirmed
    ActiveAccessPoint(ObjectPath),
    /// GetAll on the access point itself to get strength and SSID
    AccessPointProperties {
        device_path: ObjectPath,
        access_point_path: ObjectPath,
    },
}

enum Subscription {
    /// Device.StateChanged; contains the owning device's object path.
    DeviceState(ObjectPath),
    /// Device.Wireless.PropertiesChanged; contains the owning device's object path.
    WirelessProperties(ObjectPath),
    /// AccessPoint.PropertiesChanged; contains the owning device's object path.
    AccessPointProperties(ObjectPath),
}

struct WifiDevice {
    /// NetworkManager device state; compared against nm_device_state constants.
    state: u32,
    /// Device.StateChanged subscription.
    /// Duplicates the key in NMState.subscriptions for removal and unsubscription.
    state_changed: Option<MatchId>,
    /// Device.Wireless.PropertiesChanged subscription.
    /// Duplicates the key in NMState.subscriptions for removal and unsubscription.
    wireless_properties_changed: Option<MatchId>,
    /// Tracked access point while the device is activated.
    /// Unregister its subscription before clearing or replacing it.
    active_ap: Option<ActiveAccessPoint>,
}

struct ActiveAccessPoint {
    /// Object path of this device's active access point.
    path: ObjectPath,
    /// Raw SSID bytes; not necessarily valid UTF-8.
    ssid: Vec<u8>,
    /// Signal strength as a percentage from 0 to 100.
    strength: u8,
    /// AccessPoint PropertiesChanged match for tracking SSID and strength.
    /// Duplicates the key in NMState.subscriptions for removal and unsubscription.
    properties_changed: Option<MatchId>,
}

pub struct NMState {
    /// is networking enabled
    pub networking_enabled: bool,
    /// if wireless hardware is enabled (useful for kill switch)
    pub wireless_hardware_enabled: bool,
    /// if wireless networking is enabled
    /// only relevant if networking_enabled and wireless_hardware_enabled are
    /// also true. Toggle this on and off in DBus to enable and disable wifi
    pub wireless_enabled: bool,
    /// Discovered Wi-Fi devices keyed by their object paths.
    wifi_devices: HashMap<ObjectPath, WifiDevice>,
    /// Wi-Fi device selected for UI events; the first discovered device is kept.
    current_device: Option<ObjectPath>,
    /// Routes device and access point subscriptions to their owning Wi-Fi devices.
    subscriptions: HashMap<MatchId, Subscription>,
    /// Match for main-object PropertiesChanged on the NetworkManager interface.
    /// Take and unregister this match when clearing subscriptions for rediscovery.
    properties_changed: Option<MatchId>,
    /// Match for DeviceAdded on the NetworkManager main object.
    /// Take and unregister this match when clearing subscriptions for rediscovery.
    device_added: Option<MatchId>,
    /// Match for DeviceRemoved on the NetworkManager main object.
    /// Take and unregister this match when clearing subscriptions for rediscovery.
    device_removed: Option<MatchId>,
    pending: HashMap<CallId, CallType>,
    /// Follows who owns NetworkManager's name, to read it again when it
    /// comes back.
    owner_watch: OwnerWatch,
    /// Its owner as last answered: `None` before the first answer, which
    /// the install's read already covers.
    owner: Option<Option<BusName>>,
}
impl Resource for NMState {}

pub struct NetworkManagerModule;
impl Module for NetworkManagerModule {
    fn install(self, app: &mut App) {
        if app.has_resource::<NMState>() {
            return;
        }
        wifi_trace!("Install: subscribe to NetworkManager and read initial state");
        let (properties_changed, device_added, device_removed, owner_watch, call) = {
            let mut dbus = app.resource_mut::<DBus>();
            let mut bus = dbus.system();
            let properties_changed = bus.watch_properties(NM, NM_MAIN_OBJ, NM);
            let device_added = bus.add_match(
                MatchRule::signal()
                    .sender(NM)
                    .path(NM_MAIN_OBJ)
                    .interface(NM)
                    .member("DeviceAdded"),
            );
            let device_removed = bus.add_match(
                MatchRule::signal()
                    .sender(NM)
                    .path(NM_MAIN_OBJ)
                    .interface(NM)
                    .member("DeviceRemoved"),
            );
            let owner_watch = bus.watch_owner(NM);
            let call = bus.object(NM, NM_MAIN_OBJ).get_all(NM);
            (
                properties_changed,
                device_added,
                device_removed,
                owner_watch,
                call,
            )
        };

        app.insert_resource(NMState {
            networking_enabled: false,
            wireless_hardware_enabled: false,
            wireless_enabled: false,
            wifi_devices: HashMap::new(),
            current_device: None,
            subscriptions: HashMap::new(),
            properties_changed: Some(properties_changed),
            device_added: Some(device_added),
            device_removed: Some(device_removed),
            pending: HashMap::from([(call, CallType::GetAll)]),
            owner_watch,
            owner: None,
        });
        app.system(on_method_reply);
        app.system(on_signal_received);
        app.system(on_set_wifi_enabled);
        app.system(on_owner_changed);
    }
}

/// NetworkManager came, went or was replaced. Gone: forget its devices and
/// report Wi-Fi unavailable. Back, or another process in its place: forget
/// what the last one said and read it again, its devices with it. The
/// first answer only confirms the owner the install's read went to.
fn on_owner_changed(app: &mut App, event: &OwnerChanged) {
    let previous = {
        let mut state = app.resource_mut::<NMState>();
        if event.watch != state.owner_watch {
            return;
        }
        state.owner.replace(event.owner.clone())
    };
    wifi_trace!("NameOwnerChanged: {previous:?} -> {:?}", event.owner);
    match (previous, &event.owner) {
        // The first answer: the install's read is on its way, or failed.
        (None, Some(_)) => {}
        (None, None) => forget(app),
        (Some(previous), Some(owner)) if previous.as_ref() == Some(owner) => {}
        (Some(_), Some(_)) => {
            forget(app);
            read_manager(app);
        }
        (Some(_), None) => {
            forget(app);
            events::emit_state_update(app, WifiState::Unavailable);
        }
    }
}

/// Drop everything NetworkManager told us: its flags, devices, their
/// matches and the reads in flight. Its own matches stay: they follow the
/// name, whoever owns it.
fn forget(app: &mut App) {
    let matches: Vec<MatchId> = {
        let mut state = app.resource_mut::<NMState>();
        state.networking_enabled = false;
        state.wireless_hardware_enabled = false;
        state.wireless_enabled = false;
        state.current_device = None;
        state.pending.clear();
        state.wifi_devices.clear();
        state.subscriptions.drain().map(|(id, _)| id).collect()
    };
    let mut dbus = app.resource_mut::<DBus>();
    let mut bus = dbus.system();
    for id in matches {
        bus.remove_match(id);
    }
}

/// Read the manager's flags and devices, as at install.
fn read_manager(app: &mut App) {
    let call = app
        .resource_mut::<DBus>()
        .system()
        .object(NM, NM_MAIN_OBJ)
        .get_all(NM);
    app.resource_mut::<NMState>()
        .pending
        .insert(call, CallType::GetAll);
}

/// Set NetworkManager's software Wi-Fi switch. The resulting
/// PropertiesChanged signal updates [`NMState`] and emits a StateUpdate;
/// callers must not update the cached state themselves.
pub fn set_wifi_enabled(app: &mut App, enabled: bool) {
    wifi_trace!("SetWifiEnabled: request WirelessEnabled={enabled}");
    app.resource_mut::<DBus>()
        .system()
        .object(NM, NM_MAIN_OBJ)
        .set_property(NM, "WirelessEnabled", Value::Bool(enabled));
}

fn on_set_wifi_enabled(app: &mut App, event: &SetWifiEnabled) {
    set_wifi_enabled(app, event.0);
}

fn on_signal_received(app: &mut App, event: &SignalReceived) {
    // thanks LLM, very important guard
    if event.bus != BusId::System {
        return;
    }

    for match_id in &event.matches {
        let mut state = app.resource_mut::<NMState>();
        if state.device_added == Some(*match_id) {
            let (path,) = match event.msg.body::<(ObjectPath,)>() {
                Ok(body) => body,
                Err(error) => {
                    eprintln!("NetworkManager: invalid DeviceAdded: {error:?}");
                    return;
                }
            };
            wifi_trace!("DeviceAdded: {path:?}; discover device");
            let call = app
                .resource_mut::<DBus>()
                .system()
                .object(NM, path.clone())
                .get_all(NM_DEVICE);
            app.resource_mut::<NMState>()
                .pending
                .insert(call, CallType::DeviceProperties(path));
            continue;
        }
        if state.device_removed == Some(*match_id) {
            let (path,) = match event.msg.body::<(ObjectPath,)>() {
                Ok(body) => body,
                Err(error) => {
                    eprintln!("NetworkManager: invalid DeviceRemoved: {error:?}");
                    return;
                }
            };

            wifi_trace!("DeviceRemoved: {path:?}; remove tracking");
            // remove stored matches for this device
            let matches = match state.wifi_devices.remove(&path) {
                Some(device) => [
                    device.state_changed,
                    device.wireless_properties_changed,
                    device.active_ap.and_then(|ap| ap.properties_changed),
                ],
                None => [None; 3], // don't continue here, pending calls cleanup needs to happen
            };
            for id in matches.iter().flatten() {
                state.subscriptions.remove(id);
            }

            /*
            Remove pending calls.

            This is to guard against a very rare case: if NetworkManager sends
            something to DBus, and before DBus sends it to us, we receive a
            DeviceRemoved.

            We should then clean up all of these things so that DBus doesn't
            send us data from an expired device
            */
            state.pending.retain(|_, call| match call {
                CallType::DeviceProperties(device_path)
                | CallType::ActiveAccessPoint(device_path)
                | CallType::AccessPointProperties { device_path, .. } => device_path != &path,
                CallType::GetAll => true,
            });

            // modify current device to next device
            // TODO: do some sorting here to prefer something that's Active
            if state.current_device.as_ref() == Some(&path) {
                state.current_device = state.wifi_devices.keys().next().cloned();
                wifi_trace!(
                    "DeviceRemoved: selected {path:?} -> {:?}",
                    state.current_device
                );
                if state.networking_enabled
                    && state.wireless_hardware_enabled
                    && state.wireless_enabled
                    && let Some(device) = state
                        .current_device
                        .as_ref()
                        .and_then(|path| state.wifi_devices.get(path))
                {
                    let device_state = device.state;
                    let access_point = device
                        .active_ap
                        .as_ref()
                        .map(|ap| (ap.ssid.clone(), ap.strength));
                    events::emit_device_state_update(app, device_state);
                    if let Some((ssid, strength)) = access_point {
                        events::emit_ap_update(app, Some(ssid), strength);
                    } else {
                        wifi_trace!("DeviceRemoved: replacement has no AP; no APUpdate");
                    }
                } else {
                    wifi_trace!(
                        "DeviceRemoved: no UI refresh (no replacement or manager disabled)"
                    );
                }
            } else {
                wifi_trace!("DeviceRemoved: selection unchanged; no UI events");
            }

            let mut dbus = app.resource_mut::<DBus>();
            let mut bus = dbus.system();
            for id in matches.into_iter().flatten() {
                bus.remove_match(id);
            }
            continue;
        }
        if state.properties_changed == Some(*match_id) {
            let (_, properties, invalidated) = match PropertiesChanged::parse(&event.msg) {
                Ok(body) => body,
                Err(error) => {
                    eprintln!("NetworkManager: invalid PropertiesChanged: {error:?}");
                    return;
                }
            };
            let old_flags = (
                state.networking_enabled,
                state.wireless_hardware_enabled,
                state.wireless_enabled,
            );
            let [
                networking_enabled,
                wireless_hardware_enabled,
                wireless_enabled,
            ] = [
                "NetworkingEnabled",
                "WirelessHardwareEnabled",
                "WirelessEnabled",
            ]
            .map(|name| {
                if invalidated.iter().any(|property| property == name) {
                    Some(false) // if it's invalidated, set to false
                } else {
                    changed_property::<bool>(&properties, name)
                }
            });
            if let Some(enabled) = networking_enabled {
                state.networking_enabled = enabled;
            }
            if let Some(enabled) = wireless_hardware_enabled {
                state.wireless_hardware_enabled = enabled;
            }
            if let Some(enabled) = wireless_enabled {
                state.wireless_enabled = enabled;
            }
            wifi_trace!(
                "Manager.PropertiesChanged: networking {} -> {}, hardware {} -> {}, wireless {} -> {}",
                old_flags.0,
                state.networking_enabled,
                old_flags.1,
                state.wireless_hardware_enabled,
                old_flags.2,
                state.wireless_enabled
            );

            if !state.networking_enabled || !state.wireless_hardware_enabled {
                events::emit_state_update(app, WifiState::Unavailable);
            } else if !state.wireless_enabled {
                events::emit_state_update(app, WifiState::Off);
            } else if let Some(device) = state
                .current_device
                .as_ref()
                .and_then(|path| state.wifi_devices.get(path))
            {
                // Device updates may have been suppressed while a manager flag
                // was disabled. Publish the latest stored state when enabled.
                let device_state = device.state;
                // AP changes and clears are also cached without UI events while
                // disabled. Replay the full AP snapshot, including None, here:
                // another AP signal may never arrive to correct stale UI details.
                let (ssid, strength) = device
                    .active_ap
                    .as_ref()
                    .map(|ap| (Some(ap.ssid.clone()), ap.strength))
                    .unwrap_or((None, 0));
                events::emit_device_state_update(app, device_state);
                // TODO: may cause dot flickering ?
                events::emit_ap_update(app, ssid, strength);
            } else {
                wifi_trace!("Manager.PropertiesChanged: enabled, no selected device; no UI events");
            }
            continue;
        }

        let Some(subscription) = state.subscriptions.get(match_id) else {
            continue;
        };

        match subscription {
            Subscription::DeviceState(path) => {
                let (new_state, _old_state, _reason) = match event.msg.body::<(u32, u32, u32)>() {
                    Ok(body) => body,
                    Err(error) => {
                        eprintln!("NetworkManager: invalid StateChanged: {error:?}");
                        return;
                    }
                };
                let path = path.clone();
                if let Some(device) = state.wifi_devices.get_mut(&path) {
                    wifi_trace!(
                        "Device.StateChanged: {path:?} state {} -> {new_state}, reason={_reason}",
                        device.state
                    );
                    let ssid = device
                        .active_ap
                        .as_ref()
                        .map(|ap| String::from_utf8_lossy(&ap.ssid).into_owned());
                    let connection = events::connection_change(device.state, new_state, ssid);
                    device.state = new_state;
                    let selected = state.current_device.as_ref() == Some(&path);
                    let enabled = state.networking_enabled
                        && state.wireless_hardware_enabled
                        && state.wireless_enabled;
                    if selected && let Some(connection) = connection {
                        wifi_trace!("-> WifiConnectionChanged: {connection:?}");
                        app.signal(WifiConnectionChanged(connection));
                    }
                    if selected && enabled {
                        events::emit_device_state_update(app, new_state);
                    } else {
                        wifi_trace!(
                            "Device.StateChanged: cache only (not selected or manager disabled)"
                        );
                    }
                } else {
                    wifi_trace!("Device.StateChanged: {path:?} no longer tracked; ignored");
                }
            }
            Subscription::WirelessProperties(path) => {
                let (_, properties, invalidated) = match PropertiesChanged::parse(&event.msg) {
                    Ok(body) => body,
                    Err(error) => {
                        eprintln!("NetworkManager: invalid Wireless PropertiesChanged: {error:?}");
                        return;
                    }
                };

                // Invalidation wins over a supplied value. Both invalidation and "/"
                // clear the AP; absent or malformed properties leave it unchanged.
                let access_point_path = if invalidated
                    .iter()
                    .any(|name| name == "ActiveAccessPoint")
                {
                    None
                } else {
                    let Some(path) =
                        changed_property::<ObjectPath>(&properties, "ActiveAccessPoint")
                    else {
                        wifi_trace!(
                            "Wireless.PropertiesChanged: {path:?} has no valid ActiveAccessPoint update; ignored"
                        );
                        continue;
                    };
                    (path.as_str() != "/").then_some(path)
                };

                let Some(device) = state.wifi_devices.get(path) else {
                    wifi_trace!("Wireless.PropertiesChanged: {path:?} no longer tracked; ignored");
                    continue;
                };
                let unchanged =
                    device.active_ap.as_ref().map(|ap| &ap.path) == access_point_path.as_ref();
                wifi_trace!(
                    "Wireless.PropertiesChanged: {path:?} AP {:?} -> {:?}",
                    device.active_ap.as_ref().map(|ap| &ap.path),
                    access_point_path
                );
                let path = path.clone();
                // retain(true) keeps a request. Removing bookkeeping does not cancel
                // D-Bus calls; on_method_reply will ignore their eventual replies.
                state.pending.retain(|_, call| match call {
                    // An earlier read can arrive after this signal. Discard it even
                    // for None -> None, otherwise it could restore an obsolete AP.
                    CallType::ActiveAccessPoint(device_path) => device_path != &path,
                    // Keep AP-property reads for an unchanged AP or another device.
                    CallType::AccessPointProperties { device_path, .. } => {
                        unchanged || device_path != &path
                    }
                    _ => true,
                });
                if unchanged {
                    wifi_trace!("Wireless.PropertiesChanged: AP unchanged; no UI event");
                    // Preserve the existing AP data, match, and property read.
                    continue;
                }

                // Clearing and replacing share cleanup. Remove both our routing
                // entry and the D-Bus match before subscribing to the replacement.
                let device = state.wifi_devices.get_mut(&path).unwrap();
                let old_match = device.active_ap.take().and_then(|ap| ap.properties_changed);
                if let Some(id) = old_match {
                    state.subscriptions.remove(&id);
                    app.resource_mut::<DBus>().system().remove_match(id);
                }

                // None stays None. A new path gets its own subscription and initial
                // read, regardless of device state: the AP signal may arrive first.
                let active_ap = access_point_path.map(|access_point_path| {
                    wifi_trace!("Wireless.PropertiesChanged: read replacement AP details");
                    let mut dbus = app.resource_mut::<DBus>();
                    let mut bus = dbus.system();
                    let properties_changed =
                        bus.watch_properties(NM, access_point_path.clone(), NM_ACCESS_POINT);
                    // Subscribe before reading so subsequent AP changes are tracked.
                    let call = bus
                        .object(NM, access_point_path.clone())
                        .get_all(NM_ACCESS_POINT);
                    let mut state = app.resource_mut::<NMState>();
                    state.subscriptions.insert(
                        properties_changed,
                        Subscription::AccessPointProperties(path.clone()),
                    );
                    // Retain both paths so a reply applies only to this device's AP.
                    state.pending.insert(
                        call,
                        CallType::AccessPointProperties {
                            device_path: path.clone(),
                            access_point_path: access_point_path.clone(),
                        },
                    );
                    ActiveAccessPoint {
                        path: access_point_path,
                        ssid: Vec::new(),
                        strength: 0,
                        properties_changed: Some(properties_changed),
                    }
                });
                let mut state = app.resource_mut::<NMState>();
                let should_emit = state.current_device.as_ref() == Some(&path)
                    && state.networking_enabled
                    && state.wireless_hardware_enabled
                    && state.wireless_enabled;
                if let Some(device) = state.wifi_devices.get_mut(&path) {
                    device.active_ap = active_ap;
                    if should_emit {
                        // A replacement starts with unknown details; None clears
                        // the previous AP. Its property reply will fill in details.
                        let ssid = device.active_ap.as_ref().map(|ap| ap.ssid.clone());
                        events::emit_ap_update(app, ssid, 0);
                    } else {
                        wifi_trace!(
                            "Wireless.PropertiesChanged: cache only (not selected or manager disabled)"
                        );
                    }
                }
            }
            Subscription::AccessPointProperties(path) => {
                let (_, properties, invalidated) = match PropertiesChanged::parse(&event.msg) {
                    Ok(body) => body,
                    Err(error) => {
                        eprintln!(
                            "NetworkManager: invalid AccessPoint PropertiesChanged: {error:?}"
                        );
                        return;
                    }
                };
                let path = path.clone();
                let should_emit = state.current_device.as_ref() == Some(&path)
                    && state.networking_enabled
                    && state.wireless_hardware_enabled
                    && state.wireless_enabled;
                let Some(ap) = state
                    .wifi_devices
                    .get_mut(&path)
                    .and_then(|device| device.active_ap.as_mut())
                else {
                    wifi_trace!("AP.PropertiesChanged: {path:?} has no tracked AP; ignored");
                    continue;
                };
                let old_ssid = String::from_utf8_lossy(&ap.ssid).into_owned();
                let old_strength = ap.strength;

                // Invalidation takes precedence; missing or malformed values preserve the cache.
                if invalidated.iter().any(|name| name == "Ssid") {
                    ap.ssid.clear();
                } else if let Some(ssid) = changed_property::<Vec<u8>>(&properties, "Ssid") {
                    ap.ssid = ssid;
                }
                if invalidated.iter().any(|name| name == "Strength") {
                    ap.strength = 0;
                } else if let Some(strength) = changed_property::<u8>(&properties, "Strength") {
                    ap.strength = strength;
                }
                wifi_trace!(
                    "AP.PropertiesChanged: {path:?} SSID {old_ssid:?} -> {:?}, strength {old_strength} -> {}",
                    String::from_utf8_lossy(&ap.ssid),
                    ap.strength
                );
                if should_emit {
                    let ssid = ap.ssid.clone();
                    let strength = ap.strength;
                    events::emit_ap_update(app, Some(ssid), strength);
                } else {
                    wifi_trace!(
                        "AP.PropertiesChanged: cache only (not selected or manager disabled)"
                    );
                }
            }
        }
    }
}

fn on_method_reply(app: &mut App, event: &MethodReply) {
    let (call_type, message) = {
        let mut state = app.resource_mut::<NMState>();
        let Some(call_type) = state.pending.remove(&event.call) else {
            return; // another module's DBus call
        };

        let message = match &event.result {
            Ok(message) => message,
            // cleanly handle network manager not being available
            Err(error)
                if error.is("org.freedesktop.DBus.Error.ServiceUnknown")
                    || error.is("org.freedesktop.DBus.Error.NameHasNoOwner") =>
            {
                eprintln!("NetworkManager unavailable, clearing all pending calls");
                // The rest goes when its name does, and comes back with it:
                // see on_owner_changed.
                state.pending.clear();
                return;
            }
            Err(error) => {
                eprintln!("NetworkManager request failed: {error:?}");
                return;
            }
        };

        (call_type, message)
    };

    // handle messages
    match call_type {
        CallType::GetAll => {
            let (properties,) = match message.body::<(PropMap,)>() {
                Ok(body) => body,
                Err(_) => {
                    println!("NetworkManager: invalid GetAll reply");
                    return;
                }
            };
            let mut state = app.resource_mut::<NMState>();
            let old_flags = (
                state.networking_enabled,
                state.wireless_hardware_enabled,
                state.wireless_enabled,
            );

            // read necessary state
            state.networking_enabled = unwrap_property(&properties, "NetworkingEnabled");
            state.wireless_hardware_enabled =
                unwrap_property(&properties, "WirelessHardwareEnabled");
            state.wireless_enabled = unwrap_property(&properties, "WirelessEnabled");
            wifi_trace!(
                "Manager.GetAll reply: networking {} -> {}, hardware {} -> {}, wireless {} -> {}",
                old_flags.0,
                state.networking_enabled,
                old_flags.1,
                state.wireless_hardware_enabled,
                old_flags.2,
                state.wireless_enabled
            );

            // Manager restrictions take precedence over any known device state.
            if !state.networking_enabled || !state.wireless_hardware_enabled {
                events::emit_state_update(app, WifiState::Unavailable);
            } else if !state.wireless_enabled {
                events::emit_state_update(app, WifiState::Off);
            } else if let Some(device) = state
                .current_device
                .as_ref()
                .and_then(|path| state.wifi_devices.get(path))
            {
                // DeviceAdded may finish discovery before the manager's initial
                // reply. Publish its latest state now that the flags are known.
                // Otherwise, leave the initial update to the device reply.
                let device_state = device.state;
                // AP discovery may also finish before this reply, while our
                // default disabled flags suppress its UI events. Replay its
                // cached details (or clear them) rather than await another signal.
                let (ssid, strength) = device
                    .active_ap
                    .as_ref()
                    .map(|ap| (Some(ap.ssid.clone()), ap.strength))
                    .unwrap_or((None, 0));
                events::emit_device_state_update(app, device_state);
                events::emit_ap_update(app, ssid, strength);
            } else {
                wifi_trace!("Manager.GetAll reply: enabled, waiting for device discovery");
            }

            // Request all properties on devices
            let devices: Vec<ObjectPath> = unwrap_property(&properties, "Devices");
            wifi_trace!("Manager.GetAll reply: discover {} devices", devices.len());
            for path in devices {
                let call = app
                    .resource_mut::<DBus>()
                    .system()
                    .object(NM, path.clone())
                    .get_all(NM_DEVICE);
                app.resource_mut::<NMState>()
                    .pending
                    .insert(call, CallType::DeviceProperties(path));
            }
        }
        CallType::DeviceProperties(path) => {
            let (properties,) = match message.body::<(PropMap,)>() {
                Ok(body) => body,
                Err(error) => {
                    eprintln!("NetworkManager: invalid device GetAll reply: {error:?}");
                    return;
                }
            };

            let device_type: u32 = unwrap_property(&properties, "DeviceType");
            // return if the device is a wifi device or if this device already
            // exists in the hash map.
            // the device can exist in the hash map if DeviceAdded's signal ran
            // before this GetAll on this device.
            if device_type != nm_device_type::WIFI
                || app
                    .resource_mut::<NMState>()
                    .wifi_devices
                    .contains_key(&path)
            {
                wifi_trace!("Device.GetAll reply: {path:?} ignored (non-Wi-Fi or already tracked)");
                return;
            }

            let device_state: u32 = unwrap_property(&properties, "State");

            // subscribe to state change for tracking and NM_WIRELESS
            // PropertiesChanged for AccessPoint changes
            let mut dbus = app.resource_mut::<DBus>();
            let mut dbus = dbus.system();
            let state_changed = dbus.add_match(
                MatchRule::signal()
                    .sender(NM)
                    .path(path.clone())
                    .interface(NM_DEVICE)
                    .member("StateChanged"),
            );
            let wireless_properties_changed = dbus.watch_properties(NM, path.clone(), NM_WIRELESS);

            let mut state = app.resource_mut::<NMState>();
            state
                .subscriptions
                .insert(state_changed, Subscription::DeviceState(path.clone()));
            state.subscriptions.insert(
                wireless_properties_changed,
                Subscription::WirelessProperties(path.clone()),
            );
            state.wifi_devices.insert(
                path.clone(),
                WifiDevice {
                    state: device_state,
                    state_changed: Some(state_changed),
                    wireless_properties_changed: Some(wireless_properties_changed),
                    active_ap: None,
                },
            );
            if state.current_device.is_none() {
                state.current_device = Some(path.clone());
            }
            wifi_trace!(
                "Device.GetAll reply: added {path:?}, state={device_state}, selected={:?}",
                state.current_device
            );

            // Manager handlers report disabled/unavailable flags. Only the
            // selected device publishes connection state while Wi-Fi is enabled.
            if state.current_device.as_ref() == Some(&path)
                && state.networking_enabled
                && state.wireless_hardware_enabled
                && state.wireless_enabled
            {
                events::emit_device_state_update(app, device_state);
            } else {
                wifi_trace!("Device.GetAll reply: cache only (not selected or manager disabled)");
            }

            // if we're currently connected, get access point information
            if device_state == nm_device_state::ACTIVE {
                wifi_trace!("Device.GetAll reply: ACTIVE; read initial AP");
                let call = app
                    .resource_mut::<DBus>()
                    .system()
                    .object(NM, path.clone())
                    .get_property(NM_WIRELESS, "ActiveAccessPoint");
                app.resource_mut::<NMState>()
                    .pending
                    .insert(call, CallType::ActiveAccessPoint(path));
            } else {
                wifi_trace!("Device.GetAll reply: not ACTIVE; wait for AP signals");
            };
        }
        CallType::ActiveAccessPoint(path) => {
            // Properties.Get returns a variant containing the object path.
            let access_point_path = match message
                .body::<(Value,)>()
                .and_then(|(value,)| value.get::<ObjectPath>())
            {
                Ok(access_point_path) => access_point_path,
                Err(error) => {
                    eprintln!(
                        "NetworkManager: invalid ActiveAccessPoint reply for {path:?}: {error:?}"
                    );
                    return;
                }
            };
            /*
            An LLM has told me that the access point path can just be "/", even
            if the state is ACTIVE, so check for that here
            */
            if access_point_path.as_str() == "/" {
                wifi_trace!("ActiveAccessPoint reply: {path:?} has no AP; no UI event");
                return;
            }

            if app
                .resource::<NMState>()
                .wifi_devices
                .get(&path)
                .is_some_and(|device| device.active_ap.is_some())
            {
                wifi_trace!("ActiveAccessPoint reply: {path:?} already tracks an AP; ignored");
                return; // make sure access point hasn't changed from beneath us while initialising
            }

            // Subscribe to PropertiesChanged to track this access point's SSID and strength.
            let properties_changed = app.resource_mut::<DBus>().system().watch_properties(
                NM,
                access_point_path.clone(),
                NM_ACCESS_POINT,
            );
            let mut state = app.resource_mut::<NMState>();
            let Some(device) = state.wifi_devices.get_mut(&path) else {
                wifi_trace!("ActiveAccessPoint reply: {path:?} removed; ignored");
                // this else guard should never run ideally
                // It could run if device is removed while getting this
                // information
                // This is just efficient book keeping, DeviceRemoved handler
                // handles this either way
                app.resource_mut::<DBus>()
                    .system()
                    .remove_match(properties_changed);
                return;
            };
            device.active_ap = Some(ActiveAccessPoint {
                path: access_point_path.clone(),
                ssid: Vec::new(),
                strength: 0,
                properties_changed: Some(properties_changed),
            });
            wifi_trace!(
                "ActiveAccessPoint reply: {path:?} AP None -> {access_point_path:?}; read SSID/strength"
            );
            state.subscriptions.insert(
                properties_changed,
                Subscription::AccessPointProperties(path.clone()),
            );

            let call = app
                .resource_mut::<DBus>()
                .system()
                .object(NM, access_point_path.clone())
                .get_all(NM_ACCESS_POINT);
            app.resource_mut::<NMState>().pending.insert(
                call,
                CallType::AccessPointProperties {
                    device_path: path,
                    access_point_path,
                },
            );
        }
        CallType::AccessPointProperties {
            // getall on access point
            device_path,
            access_point_path,
        } => {
            let (properties,) = match message.body::<(PropMap,)>() {
                Ok(body) => body,
                Err(error) => {
                    eprintln!("NetworkManager: invalid access point GetAll reply: {error:?}");
                    return;
                }
            };

            let mut state = app.resource_mut::<NMState>();
            let should_emit = state.current_device.as_ref() == Some(&device_path)
                && state.networking_enabled
                && state.wireless_hardware_enabled
                && state.wireless_enabled;
            let Some(device) = state.wifi_devices.get_mut(&device_path) else {
                wifi_trace!("AP.GetAll reply: {device_path:?} removed; ignored");
                return;
            };
            let Some(access_point) = device.active_ap.as_mut() else {
                wifi_trace!("AP.GetAll reply: {device_path:?} has no AP; ignored");
                return;
            };
            if access_point.path != access_point_path {
                wifi_trace!("AP.GetAll reply: {device_path:?} AP changed; ignored");
                return; // if access point has changed during this point
            }

            let old_ssid = String::from_utf8_lossy(&access_point.ssid).into_owned();
            let old_strength = access_point.strength;
            access_point.ssid = unwrap_property(&properties, "Ssid");
            access_point.strength = unwrap_property(&properties, "Strength");
            wifi_trace!(
                "AP.GetAll reply: {device_path:?} SSID {old_ssid:?} -> {:?}, strength {old_strength} -> {}",
                String::from_utf8_lossy(&access_point.ssid),
                access_point.strength
            );
            if should_emit {
                let ssid = access_point.ssid.clone();
                let strength = access_point.strength;
                events::emit_ap_update(app, Some(ssid), strength);
            } else {
                wifi_trace!("AP.GetAll reply: cache only (not selected or manager disabled)");
            }
        }
    }
}

/// Helper function
/// Decode a property, logging and returning its default if missing or invalid.
fn unwrap_property<T: Decode + Type + Default>(properties: &PropMap, name: &str) -> T {
    match properties.get_as::<T>(name) {
        Some(Ok(value)) => value,
        Some(Err(error)) => {
            eprintln!("NetworkManager: invalid {name}: {error:?}");
            T::default()
        }
        None => {
            eprintln!("NetworkManager: missing {name}");
            T::default()
        }
    }
}

fn changed_property<T: Decode + Type>(properties: &PropMap, name: &str) -> Option<T> {
    match properties.get_as::<T>(name) {
        Some(Ok(value)) => Some(value),
        Some(Err(error)) => {
            eprintln!("NetworkManager: invalid {name}: {error:?}");
            None
        }
        None => None,
    }
}

#[cfg(test)]
mod tests;
