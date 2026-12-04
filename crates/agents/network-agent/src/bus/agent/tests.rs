use dbus::Body;
use dbus::fake::{FakeBus, UNIQUE};

use super::*;
use crate::bus::interface::{AGENT_IFACE, NM};
use crate::signals::{Request, RequestKind};

const NETWORK_MANAGER: &str = ":1.5";
const CONNECTION: &str = "/org/freedesktop/NetworkManager/Settings/3";
const OTHER: &str = "/org/freedesktop/NetworkManager/Settings/4";

/// The signals the agent raised, in order.
#[derive(Default)]
struct Seen(Vec<Saw>);
impl Resource for Seen {}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Saw {
    Requested(u64, Request),
    Cancelled(u64),
}

/// The agent, registered with [`NETWORK_MANAGER`].
fn agent() -> FakeBus {
    let mut bus = FakeBus::new();
    bus.owners.insert(NM.into(), NETWORK_MANAGER.into());
    assert!(install(&mut bus.app, BusId::Session));
    register::install(&mut bus.app, BusId::Session);
    bus.app
        .init_resource::<Seen>()
        .system(|app: &mut App, e: &SecretsRequested| {
            let saw = Saw::Requested(e.id, e.request.clone());
            app.resource_mut::<Seen>().0.push(saw);
        })
        .system(|app: &mut App, e: &SecretsCancelled| {
            app.resource_mut::<Seen>().0.push(Saw::Cancelled(e.id));
        });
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

fn seen(bus: &mut FakeBus) -> Vec<Saw> {
    std::mem::take(&mut bus.app.resource_mut::<Seen>().0)
}

/// Send a call; its serial.
fn send_from<B: Body>(
    bus: &mut FakeBus,
    sender: &'static str,
    member: &'static str,
    body: &B,
) -> u32 {
    let serial = bus.send(
        Message::method_call(AGENT_PATH, member)
            .with_interface(AGENT_IFACE)
            .with_destination(UNIQUE)
            .with_sender(sender)
            .with_body(body),
    );
    bus.turn();
    serial
}

/// The answer to the call with `serial`, if it came.
fn answer(bus: &mut FakeBus, serial: u32) -> Option<Message> {
    bus.received()
        .into_iter()
        .find(|m| m.reply_serial() == Some(serial))
}

/// Send a call and take its answer, which must come at once.
fn call_from<B: Body>(
    bus: &mut FakeBus,
    sender: &'static str,
    member: &'static str,
    body: &B,
) -> Message {
    let serial = send_from(bus, sender, member, body);
    answer(bus, serial).expect("the call is answered")
}

fn call<B: Body>(bus: &mut FakeBus, member: &'static str, body: &B) -> Message {
    call_from(bus, NETWORK_MANAGER, member, body)
}

fn error_name(m: &Message) -> &str {
    m.error_name().map_or("", |n| n.as_str())
}

/// A saved network named `Home`, secured by `key_mgmt`, without its secrets.
fn home(key_mgmt: &str) -> Settings {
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
            WIRELESS_SECURITY.to_owned(),
            PropMap::from([("key-mgmt".to_owned(), Value::Str(key_mgmt.into()))]),
        ),
    ])
}

type GetSecrets = (Settings, ObjectPath, String, Vec<String>, u32);

fn get_secrets(connection: Settings, path: &'static str) -> GetSecrets {
    (
        connection,
        ObjectPath::from(path),
        WIRELESS_SECURITY.to_owned(),
        Vec::new(),
        connection::ALLOW_INTERACTION,
    )
}

/// `GetSecrets` for `Home` sent: its serial, unanswered while the
/// dialog shows request `id`.
fn asked(bus: &mut FakeBus, key_mgmt: &str) -> u32 {
    let serial = send_from(
        bus,
        NETWORK_MANAGER,
        "GetSecrets",
        &get_secrets(home(key_mgmt), CONNECTION),
    );
    assert!(answer(bus, serial).is_none());
    serial
}

fn answer_with(bus: &mut FakeBus, id: u64, reply: Reply) {
    bus.app.signal(SecretsAnswer { id, reply });
    bus.turn();
}

fn password(text: &str) -> Reply {
    Reply::Password(Secret::from(text.to_owned()))
}

/// The secrets a reply carries, as `setting.key` → text.
fn secrets_of(reply: &Message) -> Vec<(String, String)> {
    let (secrets,) = reply.body::<(Settings,)>().unwrap();
    let mut out = Vec::new();
    for (setting, props) in &secrets {
        for (key, value) in props {
            let text: String = value.get().unwrap();
            out.push((format!("{setting}.{key}"), text));
        }
    }
    out.sort();
    out
}

#[test]
fn a_wifi_password_opens_the_dialog() {
    let mut bus = agent();
    asked(&mut bus, "wpa-psk");
    assert_eq!(
        seen(&mut bus),
        [Saw::Requested(
            1,
            Request {
                ssid: "Home".into(),
                kind: RequestKind::Psk,
                retry: false,
            }
        )]
    );
}

#[test]
fn the_password_is_sent_as_the_psk() {
    let mut bus = agent();
    let serial = asked(&mut bus, "sae");
    answer_with(&mut bus, 1, password("hunter2 hunter2"));
    let reply = answer(&mut bus, serial).expect("answered");
    assert_eq!(error_name(&reply), "");
    assert_eq!(
        secrets_of(&reply),
        [(
            "802-11-wireless-security.psk".into(),
            "hunter2 hunter2".into()
        )]
    );
}

#[test]
fn a_wep_key_is_sent_as_wep_key0() {
    let mut bus = agent();
    let serial = asked(&mut bus, "none");
    answer_with(&mut bus, 1, password("abcde"));
    let reply = answer(&mut bus, serial).expect("answered");
    assert_eq!(
        secrets_of(&reply),
        [("802-11-wireless-security.wep-key0".into(), "abcde".into())]
    );
}

/// `nmcli dev wifi connect` leaves `wep-key-type` unset: a passphrase
/// is asked for and sent as typed, for NetworkManager to hash.
#[test]
fn a_wep_passphrase_is_sent_as_wep_key0() {
    let mut bus = agent();
    let serial = asked(&mut bus, "none");
    assert!(matches!(
        &seen(&mut bus)[..],
        [Saw::Requested(
            1,
            Request {
                kind: RequestKind::Wep,
                ..
            }
        )]
    ));
    answer_with(&mut bus, 1, password("my secret phrase"));
    let reply = answer(&mut bus, serial).expect("answered");
    assert_eq!(error_name(&reply), "");
    assert_eq!(
        secrets_of(&reply),
        [(
            "802-11-wireless-security.wep-key0".into(),
            "my secret phrase".into()
        )]
    );
}

/// The key `wep-tx-keyidx` names, not always the first.
#[test]
fn a_wep_password_is_sent_as_the_key_in_use() {
    let mut bus = agent();
    let mut connection = home("none");
    connection
        .get_mut(WIRELESS_SECURITY)
        .unwrap()
        .insert("wep-tx-keyidx".to_owned(), Value::U32(2));
    let serial = send_from(
        &mut bus,
        NETWORK_MANAGER,
        "GetSecrets",
        &get_secrets(connection, CONNECTION),
    );
    assert!(answer(&mut bus, serial).is_none());
    answer_with(&mut bus, 1, password("abcde"));
    let reply = answer(&mut bus, serial).expect("answered");
    assert_eq!(
        secrets_of(&reply),
        [("802-11-wireless-security.wep-key2".into(), "abcde".into())]
    );
}

/// NetworkManager allows keys 0 to 3: anything else has no slot.
#[test]
fn a_wep_key_index_past_3_has_none() {
    let mut bus = agent();
    let mut connection = home("none");
    connection
        .get_mut(WIRELESS_SECURITY)
        .unwrap()
        .insert("wep-tx-keyidx".to_owned(), Value::U32(4));
    let reply = call(&mut bus, "GetSecrets", &get_secrets(connection, CONNECTION));
    assert_eq!(error_name(&reply), NO_SECRETS);
    assert!(seen(&mut bus).is_empty());
}

#[test]
fn the_user_cancelling_is_user_canceled() {
    let mut bus = agent();
    let serial = asked(&mut bus, "wpa-psk");
    answer_with(&mut bus, 1, Reply::Cancel);
    let reply = answer(&mut bus, serial).expect("answered");
    assert_eq!(error_name(&reply), USER_CANCELED);
}

#[test]
fn an_answer_to_another_request_is_ignored() {
    let mut bus = agent();
    let serial = asked(&mut bus, "wpa-psk");
    answer_with(&mut bus, 7, password("not this one"));
    assert!(answer(&mut bus, serial).is_none());
    // Still open: the right answer goes through.
    answer_with(&mut bus, 1, password("hunter22"));
    assert!(answer(&mut bus, serial).is_some());
}

#[test]
fn a_second_request_is_refused_while_one_is_open() {
    let mut bus = agent();
    let first = asked(&mut bus, "wpa-psk");
    seen(&mut bus);
    let reply = call(&mut bus, "GetSecrets", &get_secrets(home("sae"), OTHER));
    assert_eq!(error_name(&reply), NO_SECRETS);
    assert!(seen(&mut bus).is_empty());

    // The first is still answered.
    answer_with(&mut bus, 1, password("hunter22"));
    assert!(answer(&mut bus, first).is_some());
}

#[test]
fn the_next_request_after_an_answer_is_asked() {
    let mut bus = agent();
    asked(&mut bus, "wpa-psk");
    answer_with(&mut bus, 1, password("wrong one"));
    seen(&mut bus);
    // Wrong: NetworkManager asks again.
    let mut again = get_secrets(home("wpa-psk"), CONNECTION);
    again.4 |= connection::REQUEST_NEW;
    send_from(&mut bus, NETWORK_MANAGER, "GetSecrets", &again);
    assert!(matches!(
        seen(&mut bus).as_slice(),
        [Saw::Requested(2, Request { retry: true, .. })]
    ));
}

#[test]
fn network_manager_cancelling_closes_the_dialog() {
    let mut bus = agent();
    let get = asked(&mut bus, "wpa-psk");
    seen(&mut bus);
    let cancel = send_from(
        &mut bus,
        NETWORK_MANAGER,
        "CancelGetSecrets",
        &(ObjectPath::from(CONNECTION), WIRELESS_SECURITY),
    );
    let received = bus.received();
    let reply_to = |serial| received.iter().find(|m| m.reply_serial() == Some(serial));
    assert_eq!(reply_to(cancel).map(error_name), Some(""));
    assert_eq!(reply_to(get).map(error_name), Some(AGENT_CANCELED));
    assert_eq!(seen(&mut bus), [Saw::Cancelled(1)]);

    // A late answer from the dialog sends nothing.
    answer_with(&mut bus, 1, password("hunter22"));
    assert!(bus.received().is_empty());
}

#[test]
fn a_cancel_for_another_connection_changes_nothing() {
    let mut bus = agent();
    let serial = asked(&mut bus, "wpa-psk");
    seen(&mut bus);
    let reply = call(
        &mut bus,
        "CancelGetSecrets",
        &(ObjectPath::from(OTHER), WIRELESS_SECURITY),
    );
    assert_eq!(error_name(&reply), "");
    assert!(seen(&mut bus).is_empty());
    assert!(answer(&mut bus, serial).is_none());
}

#[test]
fn network_manager_leaving_closes_the_dialog() {
    let mut bus = agent();
    asked(&mut bus, "wpa-psk");
    seen(&mut bus);
    bus.send(
        Message::signal(
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameOwnerChanged",
        )
        .with_sender("org.freedesktop.DBus")
        .with_body(&(NM, NETWORK_MANAGER, "")),
    );
    bus.turn();
    assert_eq!(seen(&mut bus), [Saw::Cancelled(1)]);
}

#[test]
fn a_lost_bus_closes_the_dialog() {
    let mut bus = agent();
    asked(&mut bus, "wpa-psk");
    seen(&mut bus);
    bus.app.signal(BusDisconnected {
        bus: BusId::Session,
    });
    bus.turn();
    assert_eq!(seen(&mut bus), [Saw::Cancelled(1)]);
}

/// Refused requests get `NoSecrets` at once, so NetworkManager stops
/// waiting; no dialog opens.
#[test]
fn an_unsupported_request_has_none() {
    let mut bus = agent();
    let (connection, path, _, hints, flags) = get_secrets(home("wpa-psk"), CONNECTION);
    let reply = call(
        &mut bus,
        "GetSecrets",
        &(connection, path, "802-1x".to_owned(), hints, flags),
    );
    assert_eq!(error_name(&reply), NO_SECRETS);
    assert!(seen(&mut bus).is_empty());
}

#[test]
fn without_interaction_nothing_opens() {
    let mut bus = agent();
    let mut get = get_secrets(home("wpa-psk"), CONNECTION);
    get.4 = 0;
    let reply = call(&mut bus, "GetSecrets", &get);
    assert_eq!(error_name(&reply), NO_SECRETS);
    assert!(seen(&mut bus).is_empty());
}

#[test]
fn only_network_manager_may_call() {
    let mut bus = agent();
    let reply = call_from(
        &mut bus,
        ":1.66",
        "GetSecrets",
        &get_secrets(home("wpa-psk"), CONNECTION),
    );
    assert_eq!(error_name(&reply), PERMISSION_DENIED);
    assert!(seen(&mut bus).is_empty());
}

#[test]
fn nobody_may_call_before_the_registration() {
    let mut bus = FakeBus::new();
    assert!(install(&mut bus.app, BusId::Session));
    register::install(&mut bus.app, BusId::Session);
    bus.turn();
    bus.received();
    let reply = call(
        &mut bus,
        "GetSecrets",
        &get_secrets(home("wpa-psk"), CONNECTION),
    );
    assert_eq!(error_name(&reply), PERMISSION_DENIED);
}

/// NetworkManager stores the secrets: saving and deleting do nothing.
#[test]
fn save_and_delete_are_answered() {
    let mut bus = agent();
    for member in ["SaveSecrets", "DeleteSecrets"] {
        let reply = call(
            &mut bus,
            member,
            &(home("wpa-psk"), ObjectPath::from(CONNECTION)),
        );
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
