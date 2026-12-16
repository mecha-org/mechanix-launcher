use dbus::fake::FakeBus;

const OBEXD: &str = ":1.7";

use super::*;
use crate::bus::agent;
use crate::signals::{FileFailed, Share};

fn installed() -> FakeBus {
    let mut bus = FakeBus::new();
    bus.owners.insert(OBEX.into(), OBEXD.into());
    assert!(agent::install(&mut bus.app, BusId::Session, BusId::Session));
    install(&mut bus.app, BusId::Session);
    bus.turn();
    bus
}

fn expect_register(bus: &mut FakeBus) -> Message {
    let call = bus.expect_call("RegisterAgent");
    assert_eq!(call.destination().unwrap().as_str(), OBEX);
    assert_eq!(call.path().unwrap().as_str(), MANAGER_PATH);
    assert_eq!(call.interface().unwrap().as_str(), AGENT_MANAGER);
    let (path,) = call.body::<(ObjectPath,)>().unwrap();
    assert_eq!(path.as_str(), AGENT_PATH);
    call
}

const DAEMON: &str = "org.freedesktop.DBus";

/// What the daemon says when obexd's name changes hands.
fn owner_changed(bus: &mut FakeBus, old: &str, new: &str) {
    bus.send(
        Message::signal("/org/freedesktop/DBus", DAEMON, "NameOwnerChanged")
            .with_sender(DAEMON)
            .with_body(&(OBEX, old, new)),
    );
    bus.turn();
}

fn agents_obexd(bus: &FakeBus) -> Option<String> {
    agent::obexd(&bus.app).map(|n| n.as_str().to_owned())
}

fn registered() -> FakeBus {
    let mut bus = installed();
    let call = expect_register(&mut bus);
    bus.reply(&call, &());
    bus.turn();
    bus.received();
    bus
}

#[test]
fn registers_with_whoever_answers() {
    let bus = registered();
    assert_eq!(bus.app.resource::<Registration>().call, None);
    assert_eq!(agents_obexd(&bus).as_deref(), Some(OBEXD));
}

/// The watch's first answer names obexd, already running: the call
/// already sent is enough.
#[test]
fn a_running_obexd_is_registered_with_once() {
    let mut bus = installed();
    let call = expect_register(&mut bus);
    assert_eq!(
        bus.app.resource::<Registration>().owner.as_ref().map(|o| o.as_str()),
        Some(OBEXD)
    );
    bus.reply(&call, &());
    bus.turn();
    assert!(
        !bus.received()
            .iter()
            .any(|m| m.member().is_some_and(|m| m.as_str() == "RegisterAgent"))
    );
}

#[test]
fn a_refused_registration_is_given_up() {
    let mut bus = installed();
    let call = expect_register(&mut bus);
    bus.received();
    bus.error(&call, "org.bluez.obex.Error.AlreadyExists", "Already exists");
    bus.turn();
    assert_eq!(bus.app.resource::<Registration>().call, None);
    assert_eq!(agents_obexd(&bus), None);
    assert!(bus.received().is_empty());
}

/// obexd not installed: wait for its name, which may never come.
#[test]
fn obexd_appearing_late_is_registered_with() {
    let mut bus = installed();
    let call = expect_register(&mut bus);
    bus.received();
    bus.error(&call, SERVICE_UNKNOWN, "org.bluez.obex was not provided");
    bus.turn();
    assert!(bus.received().is_empty());

    owner_changed(&mut bus, "", OBEXD);
    let call = expect_register(&mut bus);
    bus.reply(&call, &());
    bus.turn();
    assert_eq!(agents_obexd(&bus).as_deref(), Some(OBEXD));
}

#[test]
fn obexd_starting_for_the_registration_is_not_a_restart() {
    let mut bus = installed();
    let call = expect_register(&mut bus);
    // The registration activated obexd: its name appears first.
    owner_changed(&mut bus, "", OBEXD);
    bus.reply(&call, &());
    bus.turn();
    assert!(
        !bus.received()
            .iter()
            .any(|m| m.member().is_some_and(|m| m.as_str() == "RegisterAgent"))
    );
    assert_eq!(agents_obexd(&bus).as_deref(), Some(OBEXD));
}

#[test]
fn a_restarted_obexd_is_registered_with_again() {
    let mut bus = registered();

    owner_changed(&mut bus, OBEXD, "");
    assert_eq!(agents_obexd(&bus), None);
    assert!(bus.received().is_empty());

    bus.owners.insert(OBEX.into(), ":1.9".into());
    owner_changed(&mut bus, "", ":1.9");
    let call = expect_register(&mut bus);
    bus.reply(&call, &());
    bus.turn();
    assert_eq!(agents_obexd(&bus).as_deref(), Some(":1.9"));
}

/// obexd restarts while the registration is in flight to the old one,
/// and the new one appears before the old call fails: register with the
/// new one rather than wait on an answer that ends in nothing.
#[test]
fn a_registration_sent_to_an_obexd_that_left_is_sent_again() {
    let mut bus = installed();
    let stale = expect_register(&mut bus);
    bus.received();

    owner_changed(&mut bus, OBEXD, "");
    assert!(bus.received().is_empty());
    bus.owners.insert(OBEX.into(), ":1.9".into());
    owner_changed(&mut bus, "", ":1.9");
    let call = expect_register(&mut bus);

    // The old call's failure, late, changes nothing.
    bus.error(&stale, "org.freedesktop.DBus.Error.NoReply", "gone");
    bus.turn();
    assert!(bus.app.resource::<Registration>().call.is_some());

    bus.reply(&call, &());
    bus.turn();
    assert_eq!(agents_obexd(&bus).as_deref(), Some(":1.9"));
}

/// The bus is gone for good: nothing in flight, nothing watched.
#[test]
fn a_lost_bus_ends_the_registration() {
    let mut bus = installed();
    expect_register(&mut bus);
    bus.app.signal(BusDisconnected {
        bus: BusId::Session,
    });
    bus.turn();
    let reg = bus.app.resource::<Registration>();
    assert_eq!(reg.call, None);
    assert_eq!(reg.watch, None);
    assert_eq!(reg.owner, None);
}

#[test]
fn obexd_leaving_fails_the_files_arriving() {
    #[derive(Default)]
    struct Failed(Vec<u64>);
    impl Resource for Failed {}

    let mut bus = registered();
    bus.app
        .init_resource::<Failed>()
        .system(|app: &mut App, e: &FileFailed| {
            app.resource_mut::<Failed>().0.push(e.id);
        });
    let transfer = ObjectPath::from("/org/bluez/obex/server/session0/transfer0");
    let share = Share {
        id: 4,
        device: None,
    };
    received::start(&mut bus.app, 4, share, &transfer, "photo.jpg");
    owner_changed(&mut bus, OBEXD, "");
    assert_eq!(bus.app.resource::<Failed>().0, vec![4]);
}
