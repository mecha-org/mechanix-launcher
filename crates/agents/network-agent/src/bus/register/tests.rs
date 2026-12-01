use dbus::fake::FakeBus;

const NETWORK_MANAGER: &str = ":1.5";

use super::*;

fn installed() -> FakeBus {
    let mut bus = FakeBus::new();
    bus.owners.insert(NM.into(), NETWORK_MANAGER.into());
    install(&mut bus.app, BusId::Session);
    bus.turn();
    bus
}

fn expect_register(bus: &mut FakeBus) -> Message {
    let call = bus.expect_call("Register");
    assert_eq!(call.destination().unwrap().as_str(), NM);
    assert_eq!(call.path().unwrap().as_str(), MANAGER_PATH);
    assert_eq!(call.interface().unwrap().as_str(), AGENT_MANAGER);
    let (identifier,) = call.body::<(String,)>().unwrap();
    assert_eq!(identifier, IDENTIFIER);
    call
}

fn owner_changed(bus: &mut FakeBus, old: &str, new: &str) {
    bus.send(
        Message::signal("/org/freedesktop/DBus", DAEMON, "NameOwnerChanged")
            .with_sender(DAEMON)
            .with_body(&(NM, old, new)),
    );
    bus.turn();
}

fn registered_with(bus: &FakeBus) -> Option<String> {
    network_manager(&bus.app).map(|n| n.as_str().to_owned())
}

fn registers_again(bus: &mut FakeBus) -> bool {
    bus.received()
        .iter()
        .any(|m| m.member().is_some_and(|m| m.as_str() == "Register"))
}

/// Registered with [`NETWORK_MANAGER`].
fn registered() -> FakeBus {
    let mut bus = installed();
    let call = expect_register(&mut bus);
    bus.reply(&call, &());
    bus.turn();
    bus.received();
    bus
}

#[test]
fn registers_and_takes_calls_from_who_answered() {
    let bus = registered();
    assert_eq!(bus.app.resource::<Registration>().call, None);
    assert_eq!(registered_with(&bus).as_deref(), Some(NETWORK_MANAGER));
}

#[test]
fn a_refused_registration_is_given_up() {
    let mut bus = installed();
    let call = expect_register(&mut bus);
    bus.received();
    bus.error(
        &call,
        "org.freedesktop.NetworkManager.AgentManager.PermissionDenied",
        "not in a session",
    );
    bus.turn();
    assert_eq!(bus.app.resource::<Registration>().call, None);
    assert_eq!(registered_with(&bus), None);
    assert!(bus.received().is_empty());
}

#[test]
fn network_manager_starting_for_the_registration_is_not_a_restart() {
    let mut bus = installed();
    let call = expect_register(&mut bus);
    // The registration activated NetworkManager: its name appears first.
    owner_changed(&mut bus, "", NETWORK_MANAGER);
    bus.reply(&call, &());
    bus.turn();
    assert!(!registers_again(&mut bus));
    assert_eq!(registered_with(&bus).as_deref(), Some(NETWORK_MANAGER));
}

#[test]
fn a_restarted_network_manager_is_registered_with_again() {
    let mut bus = registered();

    owner_changed(&mut bus, NETWORK_MANAGER, "");
    assert_eq!(registered_with(&bus), None);
    assert!(bus.received().is_empty());

    bus.owners.insert(NM.into(), ":1.9".into());
    owner_changed(&mut bus, "", ":1.9");
    let call = expect_register(&mut bus);
    bus.reply(&call, &());
    bus.turn();
    assert_eq!(registered_with(&bus).as_deref(), Some(":1.9"));
}

/// NetworkManager restarts while the registration is in flight to the
/// old one, and the new one appears before the old call fails: register
/// with the new one rather than wait on an answer that ends in nothing.
#[test]
fn a_registration_sent_to_a_network_manager_that_left_is_sent_again() {
    let mut bus = installed();
    let stale = expect_register(&mut bus);
    bus.received();

    owner_changed(&mut bus, NETWORK_MANAGER, "");
    assert!(bus.received().is_empty());
    bus.owners.insert(NM.into(), ":1.9".into());
    owner_changed(&mut bus, "", ":1.9");
    let call = expect_register(&mut bus);

    // The old call's failure, late, changes nothing.
    bus.error(&stale, "org.freedesktop.DBus.Error.NoReply", "gone");
    bus.turn();
    assert!(bus.app.resource::<Registration>().call.is_some());

    bus.reply(&call, &());
    bus.turn();
    assert_eq!(registered_with(&bus).as_deref(), Some(":1.9"));
}

/// The bus is gone for good: nothing in flight, nothing watched.
#[test]
fn a_lost_bus_ends_the_registration() {
    let mut bus = registered();
    bus.app.signal(BusDisconnected {
        bus: BusId::Session,
    });
    bus.turn();
    let reg = bus.app.resource::<Registration>();
    assert_eq!(reg.call, None);
    assert_eq!(reg.owner_changed, None);
    assert_eq!(reg.network_manager, None);
}

#[test]
fn network_manager_appearing_late_is_registered_with() {
    let mut bus = installed();
    let call = expect_register(&mut bus);
    bus.received();
    bus.error(
        &call,
        "org.freedesktop.DBus.Error.ServiceUnknown",
        "org.freedesktop.NetworkManager was not provided",
    );
    bus.turn();

    owner_changed(&mut bus, "", NETWORK_MANAGER);
    let call = expect_register(&mut bus);
    bus.reply(&call, &());
    bus.turn();
    assert_eq!(registered_with(&bus).as_deref(), Some(NETWORK_MANAGER));
}
