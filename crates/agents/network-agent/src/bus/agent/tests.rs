use dbus::Body;
use dbus::fake::{FakeBus, UNIQUE};

use super::*;
use crate::bus::interface::{AGENT_IFACE, NM};

const NETWORK_MANAGER: &str = ":1.5";
const CONNECTION: &str = "/org/freedesktop/NetworkManager/Settings/3";
const WIFI_SECURITY: &str = "802-11-wireless-security";

/// The agent, registered with [`NETWORK_MANAGER`].
fn agent() -> FakeBus {
    let mut bus = FakeBus::new();
    bus.owners.insert(NM.into(), NETWORK_MANAGER.into());
    assert!(install(&mut bus.app, BusId::Session));
    register::install(&mut bus.app, BusId::Session);
    bus.turn();
    let call = bus.expect_call("Register");
    bus.reply(&call, &());
    bus.turn();
    bus.received();
    assert_eq!(
        register::network_manager(&bus.app)
            .as_ref()
            .map(|n| n.as_str()),
        Some(NETWORK_MANAGER)
    );
    bus
}

fn call_from<B: Body>(
    bus: &mut FakeBus,
    sender: &'static str,
    member: &'static str,
    body: &B,
) -> Message {
    let serial = bus.send(
        Message::method_call(AGENT_PATH, member)
            .with_interface(AGENT_IFACE)
            .with_destination(UNIQUE)
            .with_sender(sender)
            .with_body(body),
    );
    bus.turn();
    bus.received()
        .into_iter()
        .find(|m| m.reply_serial() == Some(serial))
        .expect("the call is answered")
}

fn call<B: Body>(bus: &mut FakeBus, member: &'static str, body: &B) -> Message {
    call_from(bus, NETWORK_MANAGER, member, body)
}

fn error_name(m: &Message) -> &str {
    m.error_name().map_or("", |n| n.as_str())
}

/// A saved WPA2 network named `Home`, without its secrets.
fn home() -> Settings {
    Settings::from([
        (
            "connection".to_owned(),
            PropMap::from([("id".to_owned(), Value::Str("Home".into()))]),
        ),
        (
            "802-11-wireless".to_owned(),
            PropMap::from([("ssid".to_owned(), Value::from(b"Home".to_vec()))]),
        ),
        (
            WIFI_SECURITY.to_owned(),
            PropMap::from([("key-mgmt".to_owned(), Value::Str("wpa-psk".into()))]),
        ),
    ])
}

fn get_secrets(connection: Settings) -> (Settings, ObjectPath, String, Vec<String>, u32) {
    (
        connection,
        ObjectPath::from(CONNECTION),
        WIFI_SECURITY.to_owned(),
        Vec::new(),
        0x1,
    )
}

#[test]
fn get_secrets_has_none_yet() {
    let mut bus = agent();
    let reply = call(&mut bus, "GetSecrets", &get_secrets(home()));
    assert_eq!(error_name(&reply), NO_SECRETS);
}

#[test]
fn only_network_manager_may_call() {
    let mut bus = agent();
    let reply = call_from(&mut bus, ":1.66", "GetSecrets", &get_secrets(home()));
    assert_eq!(error_name(&reply), PERMISSION_DENIED);
}

#[test]
fn nobody_may_call_before_the_registration() {
    let mut bus = FakeBus::new();
    assert!(install(&mut bus.app, BusId::Session));
    register::install(&mut bus.app, BusId::Session);
    bus.turn();
    bus.received();
    let reply = call(&mut bus, "GetSecrets", &get_secrets(home()));
    assert_eq!(error_name(&reply), PERMISSION_DENIED);
}

#[test]
fn a_cancel_is_answered() {
    let mut bus = agent();
    let reply = call(
        &mut bus,
        "CancelGetSecrets",
        &(ObjectPath::from(CONNECTION), WIFI_SECURITY),
    );
    assert_eq!(error_name(&reply), "");
}

/// NetworkManager stores the secrets: saving and deleting do nothing.
#[test]
fn save_and_delete_are_answered() {
    let mut bus = agent();
    for member in ["SaveSecrets", "DeleteSecrets"] {
        let reply = call(&mut bus, member, &(home(), ObjectPath::from(CONNECTION)));
        assert_eq!(error_name(&reply), "", "{member}");
    }
}

#[test]
fn bad_arguments_fail() {
    let mut bus = agent();
    let reply = call(
        &mut bus,
        "CancelGetSecrets",
        &(ObjectPath::from(CONNECTION),),
    );
    assert_ne!(error_name(&reply), "");
}

#[test]
fn reads_the_connection() {
    let home = home();
    assert_eq!(id(&home).as_deref(), Some("Home"));
    assert_eq!(ssid(&home).as_deref(), Some("Home"));
    assert_eq!(key_mgmt(&home).as_deref(), Some("wpa-psk"));
}

#[test]
fn a_connection_without_wifi_reads_as_nothing() {
    let empty = Settings::new();
    assert_eq!(id(&empty), None);
    assert_eq!(ssid(&empty), None);
    assert_eq!(key_mgmt(&empty), None);
}

#[test]
fn an_ssid_that_is_not_utf8_still_reads() {
    let mut connection = home();
    connection
        .get_mut("802-11-wireless")
        .unwrap()
        .insert("ssid".to_owned(), Value::from(vec![b'C', 0xff]));
    assert_eq!(ssid(&connection).as_deref(), Some("C\u{fffd}"));
}
