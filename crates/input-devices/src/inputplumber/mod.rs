//! Gamepads read through [InputPlumber](https://github.com/ShadowBlip/InputPlumber),
//! which has them to itself and gives the apps a virtual pad each instead.
//! What the shell uses, the apps then never hear.
//!
//! - Its pads' buttons come over D-Bus, as [`GamepadButton`]s. It sends no
//!   sticks: the left one comes as the D-pad.
//! - Who gets the pads is [`GamepadRoute`], which the shell sets. Guide comes
//!   to us from an app too. [`router`] decides the modes that takes.
//! - A pad it reads is no longer read directly ([`crate::gamepad`]), and is
//!   again once it isn't.
//! - Everything is read again whenever it starts and a device comes or goes.
//!   A mode that a shell before us left behind is put right by that. When the
//!   system wakes too, with all let go of: a release may not have come.
//! - The virtual pads are read beside the apps, by [`crate::gamepad`].
//! - Without InputPlumber nothing here happens.

mod router;

use std::collections::HashMap;

use app::prelude::*;
use dbus::prelude::*;

use crate::module::InputDevicesModule;
use crate::types::{GamepadButton, GamepadLost, GamepadRoute, InputDevices};
use router::{Out, Report, Router};

const NAME: &str = "org.shadowblip.InputPlumber";
const PATH: &str = "/org/shadowblip/InputPlumber";
const COMPOSITE: &str = "org.shadowblip.Input.CompositeDevice";
const EVENTS: &str = "org.shadowblip.Input.DBusDevice";
const LOGIND: &str = "org.freedesktop.login1";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";

type Objects = HashMap<ObjectPath, HashMap<String, PropMap>>;

struct InputPlumber {
    bus: BusId,
    owner: OwnerWatch,
    /// Devices coming and going.
    objects: MatchId,
    properties: MatchId,
    events: MatchId,
    /// The system going to sleep, or waking.
    sleep: MatchId,
    router: Router,
    /// It is on the bus.
    running: bool,
    reading: Option<CallId>,
    /// The modes being set, and of which composite device.
    setting: Vec<(CallId, String)>,
}
impl Resource for InputPlumber {}

/// Install after `RingModule` and `DBusModule::new().system()`. Installs
/// [`InputDevicesModule`] (a no-op if the host has).
pub struct InputPlumberModule;

impl Module for InputPlumberModule {
    fn install(self, app: &mut App) {
        install(app, BusId::System);
    }
}

fn install(app: &mut App, bus: BusId) {
    if app.has_resource::<InputPlumber>() {
        return;
    }
    app.add_module(InputDevicesModule);
    app.init_resource::<GamepadRoute>();
    let input_plumber = {
        let mut dbus = app.resource_mut::<DBus>();
        let mut on = the_bus(&mut dbus, bus);
        let signal = || MatchRule::signal().sender(NAME);
        InputPlumber {
            bus,
            owner: on.watch_owner(NAME),
            objects: on.add_match(signal().path(PATH).interface(OBJECT_MANAGER)),
            properties: on.add_match(
                signal()
                    .interface("org.freedesktop.DBus.Properties")
                    .member("PropertiesChanged")
                    .arg(0, COMPOSITE),
            ),
            events: on.add_match(signal().interface(EVENTS).member("InputEvent")),
            sleep: on.add_match(
                MatchRule::signal()
                    .sender(LOGIND)
                    .interface("org.freedesktop.login1.Manager")
                    .member("PrepareForSleep"),
            ),
            router: Router::default(),
            running: false,
            reading: None,
            setting: Vec::new(),
        }
    };
    app.insert_resource(input_plumber);
    app.system(on_owner)
        .system(on_signal)
        .system(on_reply)
        .system(on_route);
}

fn the_bus(dbus: &mut DBus, id: BusId) -> Bus<'_> {
    dbus.bus(id).expect("DBusModule was asked for it")
}

/// Ask for every device. An answer still to come is out of date.
fn read(app: &mut App) {
    let (mut ip, mut dbus) = app.query::<(ResMut<InputPlumber>, ResMut<DBus>)>();
    if let Some(call) = ip.reading.take() {
        the_bus(&mut dbus, ip.bus).cancel(call);
    }
    let mut object = the_bus(&mut dbus, ip.bus).object(NAME, PATH);
    ip.reading = Some(object.call(OBJECT_MANAGER, "GetManagedObjects", &()));
}

/// Tell the router something, and do what it answers.
fn feed(app: &mut App, f: impl FnOnce(&mut Router) -> Vec<Out>) {
    let out = f(&mut app.resource_mut::<InputPlumber>().router);
    for out in out {
        match out {
            Out::Button(pad, button, pressed) => app.signal(GamepadButton {
                pad,
                button,
                pressed,
            }),
            Out::Lost(pad) => app.signal(GamepadLost { pad }),
            Out::Set(path, mode) => {
                tracing::debug!(path, ?mode, "input-devices: setting InputPlumber's mode");
                let (mut ip, mut dbus) = app.query::<(ResMut<InputPlumber>, ResMut<DBus>)>();
                let at = ObjectPath::new(&path).expect("it came from the bus");
                let mode = Value::U32(mode as u32);
                let mut object = the_bus(&mut dbus, ip.bus).object(NAME, at);
                let call = object.set_property(COMPOSITE, "InterceptMode", mode);
                ip.setting.push((call, path));
            }
        }
    }
}

/// As [`feed`], for what can change which nodes it reads.
fn feed_sources(app: &mut App, f: impl FnOnce(&mut Router) -> Vec<Out>) {
    feed(app, f);
    let sources = app.resource::<InputPlumber>().router.sources();
    let sources = sources.map(str::to_owned).collect();
    crate::gamepad::leave_to_inputplumber(app, sources);
}

/// It started (or is there already), or stopped: what was known is of
/// another run.
fn on_owner(app: &mut App, e: &OwnerChanged) {
    if e.watch != app.resource::<InputPlumber>().owner {
        return;
    }
    let mut ip = app.resource_mut::<InputPlumber>();
    ip.setting.clear();
    ip.running = e.owner.is_some();
    feed_sources(app, |r| {
        r.report(Vec::new(), || unreachable!("none is new"))
    });
    if e.owner.is_some() {
        tracing::info!("input-devices: InputPlumber is there, reading its gamepads");
        read(app);
    }
}

fn on_route(app: &mut App, _: &OnChanged<GamepadRoute>) {
    let route = *app.resource::<GamepadRoute>();
    feed(app, |r| r.set_route(route));
}

fn on_signal(app: &mut App, e: &SignalReceived) {
    let ip = app.resource::<InputPlumber>();
    let is = |id: MatchId| e.matches.contains(&id);
    if is(ip.events) {
        let Ok((event, value)) = e.msg.body::<(String, f64)>() else {
            return;
        };
        if let (Some(from), Some(button)) = (e.msg.path(), router::button(&event)) {
            feed(app, |r| r.heard(from.as_str(), button, value > 0.5));
        }
    } else if is(ip.properties) {
        let Ok((_, changed, _)) = PropertiesChanged::parse(&e.msg) else {
            return;
        };
        let sources = changed.get_as::<Vec<String>>("SourceDevicePaths");
        if let (Some(path), Some(Ok(sources))) = (e.msg.path(), sources) {
            feed_sources(app, |r| r.sources_changed(path.as_str(), sources));
        }
    } else if is(ip.sleep) {
        if ip.running && e.msg.body::<(bool,)>().is_ok_and(|(asleep,)| !asleep) {
            feed(app, Router::let_go);
            read(app);
        }
    } else if is(ip.objects) && is_of_a_device(&e.msg) {
        read(app);
    }
}

/// A composite device came or went, not one of its many parts.
fn is_of_a_device(msg: &Message) -> bool {
    if let Ok((_, added)) = msg.body::<(ObjectPath, HashMap<String, PropMap>)>() {
        return added.contains_key(COMPOSITE);
    }
    msg.body::<(ObjectPath, Vec<String>)>()
        .is_ok_and(|(_, removed)| removed.iter().any(|i| i == COMPOSITE))
}

fn on_reply(app: &mut App, e: &MethodReply) {
    let mut ip = app.resource_mut::<InputPlumber>();
    if let Some(at) = ip.setting.iter().position(|(call, _)| *call == e.call) {
        let (_, path) = ip.setting.swap_remove(at);
        if let Err(error) = &e.result {
            tracing::warn!(path, ?error, "input-devices: InputPlumber's mode not set");
        }
        feed(app, |r| r.set_done(&path));
        return;
    }
    if ip.reading != Some(e.call) {
        return;
    }
    ip.reading = None;
    match e.result.as_ref().map(|msg| msg.body::<(Objects,)>()) {
        Ok(Ok((objects,))) => {
            let reports = reports(objects);
            tracing::debug!(?reports, "input-devices: InputPlumber's devices");
            let mut id = app.resource::<InputDevices>().next_id;
            feed_sources(app, |r| {
                r.report(reports, || {
                    id += 1;
                    crate::types::DeviceId(id)
                })
            });
            app.resource_mut::<InputDevices>().next_id = id;
        }
        Ok(Err(error)) => tracing::warn!(?error, "input-devices: InputPlumber's devices"),
        Err(error) => tracing::warn!(?error, "input-devices: reading InputPlumber's devices"),
    }
}

/// The composite devices among `objects`, by path.
fn reports(objects: Objects) -> Vec<Report> {
    let mut reports: Vec<Report> = objects
        .into_iter()
        .filter_map(|(path, interfaces)| {
            let device = interfaces.get(COMPOSITE)?;
            let list = |key| device.get_as(key).and_then(Result::ok).unwrap_or_default();
            Some(Report {
                path: path.as_str().to_owned(),
                sources: list("SourceDevicePaths"),
                events: list("DbusDevices"),
                mode: device.get_as("InterceptMode").and_then(Result::ok),
            })
        })
        .collect();
    reports.sort_by(|a, b| a.path.cmp(&b.path));
    reports
}

#[cfg(test)]
mod tests;
