use dbus::fake::FakeBus;

use super::*;
use crate::types::{Button, DeviceId};

const OWNER: &str = ":1.30";
const LOGIND_OWNER: &str = ":1.31";
const C0: &str = "/org/shadowblip/InputPlumber/CompositeDevice0";
const DBUS0: &str = "/org/shadowblip/InputPlumber/devices/target/dbus0";

#[derive(Debug, PartialEq)]
enum Heard {
    Button(DeviceId, Button, bool),
    Lost(DeviceId),
}

#[derive(Default)]
struct All(Vec<Heard>);
impl Resource for All {}

fn bus() -> FakeBus {
    let mut bus = FakeBus::new();
    bus.app
        .init_resource::<All>()
        .system(|app: &mut App, e: &GamepadButton| {
            let heard = Heard::Button(e.pad, e.button, e.pressed);
            app.resource_mut::<All>().0.push(heard);
        })
        .system(|app: &mut App, e: &GamepadLost| {
            app.resource_mut::<All>().0.push(Heard::Lost(e.pad));
        });
    bus
}

fn heard(bus: &mut FakeBus) -> Vec<Heard> {
    std::mem::take(&mut bus.app.resource_mut::<All>().0)
}

const PAD0: &str = "/org/shadowblip/InputPlumber/devices/target/gamepad0";
const KEYBOARD0: &str = "/org/shadowblip/InputPlumber/devices/target/keyboard0";

fn composite(mode: u32) -> HashMap<String, PropMap> {
    let list = |s: &str| Value::from(vec![s.to_owned()]);
    let targets = vec![PAD0.to_owned(), KEYBOARD0.to_owned()];
    let properties = PropMap::from([
        ("SourceDevicePaths".into(), list("/dev/input/event900")),
        ("DbusDevices".into(), list(DBUS0)),
        ("InterceptMode".into(), Value::U32(mode)),
        ("TargetDevices".into(), Value::from(targets)),
    ]);
    HashMap::from([(COMPOSITE.into(), properties)])
}

fn target(kind: &str) -> HashMap<String, PropMap> {
    let kind = Value::from(kind.to_owned());
    HashMap::from([(TARGET.into(), PropMap::from([("DeviceType".into(), kind)]))])
}

/// Answer the read under way with one composite device, in `mode`, which
/// emulates an Xbox 360 pad and a keyboard.
fn answer(bus: &mut FakeBus, mode: u32) {
    let call = bus.expect_call("GetManagedObjects");
    let path = |p| ObjectPath::new(p).unwrap();
    let objects: Objects = HashMap::from([
        (path(C0), composite(mode)),
        (path(PAD0), target("xb360")),
        (path(KEYBOARD0), target("keyboard")),
        (
            path("/org/shadowblip/InputPlumber/Manager"),
            HashMap::from([("org.shadowblip.InputManager".into(), PropMap::new())]),
        ),
    ]);
    bus.reply(&call, &(objects,));
    bus.turn();
}

/// The mode asked for, which is then set.
fn mode_set(bus: &mut FakeBus) -> u32 {
    let call = bus.expect_call("Set");
    assert_eq!(call.path().unwrap().as_str(), C0);
    let (interface, name, value) = call.body::<(String, String, Value)>().unwrap();
    assert_eq!((interface.as_str(), &*name), (COMPOSITE, "InterceptMode"));
    bus.reply(&call, &());
    bus.turn();
    let Value::U32(mode) = value else {
        panic!("a mode is a u32: {value:?}");
    };
    mode
}

fn no_mode_set(bus: &mut FakeBus) {
    let sent = bus.received();
    let set = |m: &Message| m.member().is_some_and(|m| m.as_str() == "Set");
    assert!(!sent.iter().any(set));
}

fn input(bus: &mut FakeBus, event: &str, value: f64) {
    bus.send(
        Message::signal(DBUS0, EVENTS, "InputEvent")
            .with_sender(OWNER)
            .with_body(&(event, value)),
    );
    bus.turn();
}

fn owner_changed(bus: &mut FakeBus, old: &str, new: &str) {
    let daemon = "org.freedesktop.DBus";
    bus.send(
        Message::signal("/org/freedesktop/DBus", daemon, "NameOwnerChanged")
            .with_sender(daemon)
            .with_body(&(NAME, old, new)),
    );
    bus.turn();
}

/// InputPlumber runs, with one pad left to the apps.
fn ready() -> FakeBus {
    let mut bus = bus();
    bus.owners.insert(NAME.into(), OWNER.into());
    bus.owners.insert(LOGIND.into(), LOGIND_OWNER.into());
    install(&mut bus.app, BusId::Session);
    bus.turn();
    answer(&mut bus, 1);
    no_mode_set(&mut bus);
    bus
}

#[test]
fn guide_over_an_app_is_heard_and_the_pad_given_back() {
    let mut bus = ready();
    input(&mut bus, "ui_guide", 1.0);
    assert_eq!(mode_set(&mut bus), 3);
    input(&mut bus, "ui_context", 1.0);
    input(&mut bus, "ui_context", 0.0);
    input(&mut bus, "ui_volume_up", 1.0);
    no_mode_set(&mut bus);
    input(&mut bus, "ui_guide", 0.0);
    assert_eq!(mode_set(&mut bus), 1);
    let heard = heard(&mut bus);
    let Heard::Button(pad, ..) = heard[0] else {
        panic!("{heard:?}");
    };
    let button = |b, pressed| Heard::Button(pad, b, pressed);
    assert_eq!(
        heard,
        [
            button(Button::Guide, true),
            button(Button::West, true),
            button(Button::West, false),
            button(Button::Guide, false),
        ]
    );
}

#[test]
fn the_route_sets_the_mode() {
    let mut bus = ready();
    *bus.app.resource_mut::<GamepadRoute>() = GamepadRoute::Shell;
    bus.turn();
    assert_eq!(mode_set(&mut bus), 3);
    *bus.app.resource_mut::<GamepadRoute>() = GamepadRoute::Apps;
    bus.turn();
    assert_eq!(mode_set(&mut bus), 1);
}

#[test]
fn a_restart_lets_go_and_sets_the_mode_again() {
    let mut bus = ready();
    input(&mut bus, "ui_guide", 1.0);
    assert_eq!(mode_set(&mut bus), 3);
    heard(&mut bus);
    owner_changed(&mut bus, OWNER, "");
    assert!(matches!(heard(&mut bus)[..], [Heard::Lost(_)]));
    owner_changed(&mut bus, "", OWNER);
    answer(&mut bus, 0);
    assert_eq!(mode_set(&mut bus), 1);
}

#[test]
fn a_pad_pulled_out_lets_go() {
    let mut bus = ready();
    input(&mut bus, "ui_guide", 1.0);
    assert_eq!(mode_set(&mut bus), 3);
    heard(&mut bus);
    let changed = PropMap::from([(
        "SourceDevicePaths".into(),
        Value::from(Vec::<String>::new()),
    )]);
    bus.send(
        Message::signal(C0, "org.freedesktop.DBus.Properties", "PropertiesChanged")
            .with_sender(OWNER)
            .with_body(&(COMPOSITE, changed, Vec::<String>::new())),
    );
    bus.turn();
    assert!(matches!(heard(&mut bus)[..], [Heard::Lost(_)]));
    assert_eq!(mode_set(&mut bus), 1);
}

#[test]
fn waking_lets_go_and_reads_again() {
    let mut bus = ready();
    input(&mut bus, "ui_guide", 1.0);
    assert_eq!(mode_set(&mut bus), 3);
    heard(&mut bus);
    let sleep = |bus: &mut FakeBus, asleep: bool| {
        let manager = "org.freedesktop.login1.Manager";
        bus.send(
            Message::signal("/org/freedesktop/login1", manager, "PrepareForSleep")
                .with_sender(LOGIND_OWNER)
                .with_body(&(asleep,)),
        );
        bus.turn();
    };
    sleep(&mut bus, true);
    assert_eq!(heard(&mut bus), []);
    sleep(&mut bus, false);
    assert!(matches!(heard(&mut bus)[..], [Heard::Lost(_)]));
    answer(&mut bus, 3);
    assert_eq!(mode_set(&mut bus), 1);
}

fn added(bus: &mut FakeBus, path: &str, interfaces: HashMap<String, PropMap>) {
    let path = ObjectPath::new(path).unwrap();
    bus.send(
        Message::signal(PATH, OBJECT_MANAGER, "InterfacesAdded")
            .with_sender(OWNER)
            .with_body(&(path, interfaces)),
    );
    bus.turn();
}

/// Let the targets settle. Blocks for [`QUIET`].
fn quiet(bus: &mut FakeBus) {
    while bus.app.resource::<InputPlumber>().quiet.is_some() {
        Ring::turn(&mut bus.app);
        bus.turn();
    }
}

fn asked(bus: &mut FakeBus, method: &str) -> Vec<String> {
    let call = bus.expect_call(method);
    assert_eq!(call.path().unwrap().as_str(), C0);
    let (list,) = call.body::<(Vec<String>,)>().unwrap();
    bus.reply(&call, &());
    bus.turn();
    list
}

#[test]
fn the_emulated_pad_is_changed_once_the_targets_settle() {
    let mut bus = ready();
    *bus.app.resource_mut::<EmulatedPad>() = EmulatedPad::XboxElite;
    bus.turn();
    let set = |m: &Message| m.member().is_some_and(|m| m.as_str() == "SetTargetDevices");
    assert!(!bus.received().iter().any(set), "they may be incomplete");
    quiet(&mut bus);
    answer(&mut bus, 1);
    assert_eq!(
        asked(&mut bus, "SetTargetDevices"),
        ["xbox-elite", "keyboard"]
    );
    // The new one comes: all is looked at again.
    added(&mut bus, PAD0, target("xbox-elite"));
    assert!(bus.app.resource::<InputPlumber>().quiet.is_some());
}

#[test]
fn guide_is_sent_to_the_app_after_the_chord() {
    let mut bus = ready();
    input(&mut bus, "ui_guide", 1.0);
    assert_eq!(mode_set(&mut bus), 3);
    let Heard::Button(pad, ..) = heard(&mut bus)[0] else {
        panic!("a press");
    };
    bus.app.signal(SendGuide { pad });
    bus.turn();
    input(&mut bus, "ui_guide", 0.0);
    assert_eq!(mode_set(&mut bus), 1);
    assert_eq!(asked(&mut bus, "SendButtonChord"), ["Gamepad:Button:Guide"]);
}

#[test]
fn a_device_that_comes_is_read() {
    let mut bus = ready();
    let mut added = |interfaces: HashMap<String, PropMap>| {
        added(&mut bus, C0, interfaces);
        let sent = bus.received();
        let read = |m: &Message| {
            m.member()
                .is_some_and(|m| m.as_str() == "GetManagedObjects")
        };
        sent.iter().any(read)
    };
    assert!(added(composite(1)));
    assert!(!added(HashMap::from([(EVENTS.into(), PropMap::new())])));
}

#[test]
fn without_inputplumber_nothing_is_asked() {
    let mut bus = bus();
    install(&mut bus.app, BusId::Session);
    bus.turn();
    *bus.app.resource_mut::<GamepadRoute>() = GamepadRoute::Shell;
    bus.turn();
    let sent = bus.received();
    let to_it = |m: &Message| m.destination().is_some_and(|d| d.as_str() == NAME);
    assert!(!sent.iter().any(to_it));
}
