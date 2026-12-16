use std::collections::HashMap;
use std::path::PathBuf;

use dbus::fake::{FakeBus, UNIQUE};

use super::*;
use crate::signals::{FileFailed, FileReceived, Share};
use crate::bus::interface::{
    AGENT_IFACE, BLUEZ, DEVICE_IFACE, OBEX, SESSION_IFACE, TRANSFER_IFACE,
};

const OBEXD: &str = ":1.7";
const TRANSFER: &str = "/org/bluez/obex/server/session0/transfer0";
const TRANSFER2: &str = "/org/bluez/obex/server/session1/transfer0";

/// The signals the agent raised, in order.
#[derive(Default)]
struct Seen(Vec<Saw>);
impl Resource for Seen {}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Saw {
    Requested(Request),
    Cancelled(u64),
    Received(FileReceived),
    Failed(FileFailed),
    /// A device named: its name and icon.
    Device(u64, String, Option<String>),
}

/// The test's own folder, for obexd's files and the downloads. Only
/// tests that [`write`] make it, and they remove it.
fn folder() -> PathBuf {
    std::env::temp_dir().join(format!(
        "obex-agent-{}-{}",
        std::process::id(),
        std::thread::current().name().unwrap_or("test").replace("::", "-")
    ))
}

/// Where push `id`'s `photo.jpg` is written while it arrives.
fn cached(id: u64) -> PathBuf {
    folder().join(format!("obexd/{id}-photo.jpg"))
}

/// Write push `id`'s `photo.jpg`, as obexd does.
fn write(id: u64) {
    std::fs::create_dir_all(folder().join("obexd")).unwrap();
    std::fs::write(cached(id), "a photo").unwrap();
}

/// What accepting the first push, from [`PHONE`], accepted.
fn share() -> Share {
    Share {
        id: 1,
        device: Some(PHONE.into()),
    }
}

/// Push `id`'s `photo.jpg`, arrived and saved as `saved`.
fn photo(id: u64, saved: &str) -> Saw {
    Saw::Received(FileReceived {
        id,
        share: share(),
        name: "photo.jpg".into(),
        path: folder().join("Downloads").join(saved),
    })
}

/// Push `id`'s `photo.jpg`, given up.
fn no_photo(id: u64) -> Saw {
    Saw::Failed(FileFailed {
        id,
        share: share(),
        name: "photo.jpg".into(),
    })
}

/// The path a push was accepted with.
fn path_in(reply: &Message) -> PathBuf {
    reply.body::<(String,)>().unwrap().0.into()
}

fn agent() -> FakeBus {
    let mut bus = FakeBus::new();
    bus.owners.insert(OBEX.into(), OBEXD.into());
    assert!(install(&mut bus.app, BusId::Session, BusId::Session));
    received::set_folder(&mut bus.app, &folder());
    bus.app
        .init_resource::<Seen>()
        .system(|app: &mut App, e: &PushRequested| {
            app.resource_mut::<Seen>()
                .0
                .push(Saw::Requested(e.0.clone()));
        })
        .system(|app: &mut App, e: &PushCancelled| {
            app.resource_mut::<Seen>().0.push(Saw::Cancelled(e.id));
        })
        .system(|app: &mut App, e: &FileReceived| {
            app.resource_mut::<Seen>().0.push(Saw::Received(e.clone()));
        })
        .system(|app: &mut App, e: &FileFailed| {
            app.resource_mut::<Seen>().0.push(Saw::Failed(e.clone()));
        })
        .system(|app: &mut App, e: &PushDevice| {
            app.resource_mut::<Seen>().0.push(Saw::Device(
                e.id,
                e.device.name.clone(),
                e.device.icon.clone(),
            ));
        });
    set_obexd(&mut bus.app, Some(BusName::new(OBEXD).unwrap()));
    bus.turn();
    bus.received();
    bus
}

fn seen(bus: &mut FakeBus) -> Vec<Saw> {
    std::mem::take(&mut bus.app.resource_mut::<Seen>().0)
}

fn call_from(sender: &'static str, member: &'static str) -> Message {
    Message::method_call(AGENT_PATH, member)
        .with_interface(AGENT_IFACE)
        .with_destination(UNIQUE)
        .with_sender(sender)
}

fn push(bus: &mut FakeBus, transfer: &'static str) -> u32 {
    let serial = bus.send(call_from(OBEXD, "AuthorizePush").with_body(&(ObjectPath::from(transfer),)));
    bus.turn();
    serial
}

fn send_empty(bus: &mut FakeBus, member: &'static str) -> u32 {
    let serial = bus.send(call_from(OBEXD, member));
    bus.turn();
    serial
}

/// The answer to the call with `serial`, if any.
fn answer(received: &[Message], serial: u32) -> Option<&Message> {
    received.iter().find(|m| m.reply_serial() == Some(serial))
}

fn error_name(m: &Message) -> &str {
    m.error_name().map_or("", |n| n.as_str())
}

/// The `GetAll` the agent sent for `transfer`.
fn expect_read(bus: &mut FakeBus, transfer: &str) -> Message {
    let call = bus.expect_call("GetAll");
    assert_eq!(call.destination().unwrap().as_str(), OBEX);
    assert_eq!(call.path().unwrap().as_str(), transfer);
    assert_eq!(call.body::<(String,)>().unwrap().0, TRANSFER_IFACE);
    call
}

fn file(name: &str, size: u64) -> PropMap {
    PropMap::from([
        ("Name".to_owned(), Value::Str(name.into())),
        ("Size".to_owned(), Value::U64(size)),
    ])
}

/// Push `transfer` and read it as `photo.jpg`: the request shown.
fn shown(bus: &mut FakeBus, transfer: &'static str) -> (u32, Request) {
    let serial = push(bus, transfer);
    let read = expect_read(bus, transfer);
    bus.reply(&read, &(file("photo.jpg", 2048),));
    bus.turn();
    match seen(bus).as_slice() {
        [Saw::Requested(r)] => (serial, r.clone()),
        other => panic!("expected one request, saw {other:?}"),
    }
}

fn answer_with(bus: &mut FakeBus, id: u64, reply: Reply) {
    bus.app.signal(PushAnswer { id, reply });
    bus.turn();
}

const SESSION: &str = "/org/bluez/obex/server/session0";
const PHONE: &str = "AA:BB:CC:DD:EE:FF";

/// `photo.jpg`, in the session [`SESSION`].
fn file_in_session() -> PropMap {
    let mut props = file("photo.jpg", 2048);
    props.insert("Session".into(), Value::ObjectPath(ObjectPath::from(SESSION)));
    props
}

/// The `GetAll` the agent sent for the session's address.
fn expect_session_read(bus: &mut FakeBus) -> Message {
    let call = bus.expect_call("GetAll");
    assert_eq!(call.destination().unwrap().as_str(), OBEX);
    assert_eq!(call.path().unwrap().as_str(), SESSION);
    assert_eq!(call.body::<(String,)>().unwrap().0, SESSION_IFACE);
    call
}

fn destination(address: &str) -> PropMap {
    PropMap::from([("Destination".to_owned(), Value::Str(address.into()))])
}

/// bluetoothd's objects, holding the phone named `alias`.
fn devices(alias: &str) -> HashMap<ObjectPath, HashMap<String, PropMap>> {
    HashMap::from([(
        ObjectPath::from("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF"),
        HashMap::from([(
            DEVICE_IFACE.to_owned(),
            PropMap::from([
                ("Address".to_owned(), Value::Str(PHONE.into())),
                ("Alias".to_owned(), Value::Str(alias.into())),
                ("Icon".to_owned(), Value::Str("phone".into())),
            ]),
        )]),
    )])
}

/// Push and read `photo.jpg` sent from [`PHONE`]: the request shown,
/// with the device lookup sent and unanswered.
fn shown_from_phone(bus: &mut FakeBus) -> (u32, Request, Message) {
    let serial = push(bus, TRANSFER);
    let read = expect_read(bus, TRANSFER);
    bus.reply(&read, &(file_in_session(),));
    bus.turn();
    let session = expect_session_read(bus);
    bus.reply(&session, &(destination(PHONE),));
    bus.turn();
    let request = match seen(bus).as_slice() {
        [Saw::Requested(r)] => r.clone(),
        other => panic!("expected one request, saw {other:?}"),
    };
    let lookup = bus.expect_call("GetManagedObjects");
    assert_eq!(lookup.destination().unwrap().as_str(), BLUEZ);
    (serial, request, lookup)
}

#[test]
fn a_push_shows_its_device_by_address_then_by_name() {
    let mut bus = agent();
    let (_, request, lookup) = shown_from_phone(&mut bus);
    assert_eq!(
        request.device,
        Some(DeviceInfo {
            address: PHONE.into(),
            name: PHONE.into(),
            icon: None
        })
    );
    bus.reply(&lookup, &(devices("Pixel 9"),));
    bus.turn();
    assert_eq!(
        seen(&mut bus),
        vec![Saw::Device(request.id, "Pixel 9".into(), Some("phone".into()))]
    );
}

#[test]
fn a_device_bluetoothd_does_not_know_keeps_its_address() {
    let mut bus = agent();
    let (_, _, lookup) = shown_from_phone(&mut bus);
    bus.reply(&lookup, &(HashMap::<ObjectPath, HashMap<String, PropMap>>::new(),));
    bus.turn();
    assert!(seen(&mut bus).is_empty());
}

#[test]
fn a_failed_lookup_keeps_the_address() {
    let mut bus = agent();
    let (serial, request, lookup) = shown_from_phone(&mut bus);
    bus.error(&lookup, "org.freedesktop.DBus.Error.ServiceUnknown", "no bluez");
    bus.turn();
    assert!(seen(&mut bus).is_empty());
    // Still open, and answerable.
    answer_with(&mut bus, request.id, Reply::Accept);
    assert!(answer(&bus.received(), serial).is_some());
}

#[test]
fn a_lookup_after_the_push_ended_is_dropped() {
    let mut bus = agent();
    let (_, request, lookup) = shown_from_phone(&mut bus);
    answer_with(&mut bus, request.id, Reply::Reject);
    bus.received();
    bus.reply(&lookup, &(devices("Pixel 9"),));
    bus.turn();
    assert!(seen(&mut bus).is_empty());
}

#[test]
fn a_failed_session_read_shows_the_file_without_a_device() {
    let mut bus = agent();
    push(&mut bus, TRANSFER);
    let read = expect_read(&mut bus, TRANSFER);
    bus.reply(&read, &(file_in_session(),));
    bus.turn();
    let session = expect_session_read(&mut bus);
    bus.error(&session, "org.freedesktop.DBus.Error.UnknownObject", "gone");
    bus.turn();
    match seen(&mut bus).as_slice() {
        [Saw::Requested(r)] => {
            assert_eq!(r.file.name, "photo.jpg");
            assert_eq!(r.device, None);
        }
        other => panic!("expected one request, saw {other:?}"),
    }
    assert!(
        !bus.received()
            .iter()
            .any(|m| m.member().is_some_and(|m| m.as_str() == "GetManagedObjects"))
    );
}

#[test]
fn a_push_is_read_then_shown() {
    let mut bus = agent();
    let serial = push(&mut bus, TRANSFER);
    // Not shown, nor answered, until read.
    assert!(seen(&mut bus).is_empty());
    let read = expect_read(&mut bus, TRANSFER);
    assert!(answer(&bus.received(), serial).is_none());

    bus.reply(&read, &(file("photo.jpg", 2048),));
    bus.turn();
    assert_eq!(
        seen(&mut bus),
        vec![Saw::Requested(Request {
            id: 1,
            transfer: ObjectPath::from(TRANSFER),
            file: FileInfo {
                name: "photo.jpg".into(),
                size: Some(2048)
            },
            // No session to say who sends.
            device: None,
        })]
    );
    assert!(answer(&bus.received(), serial).is_none());
}

#[test]
fn accepting_answers_where_to_write_the_file() {
    let mut bus = agent();
    let (serial, request) = shown(&mut bus, TRANSFER);
    answer_with(&mut bus, request.id, Reply::Accept);
    let received = bus.received();
    let reply = answer(&received, serial).expect("answered");
    assert!(reply.error_name().is_none());
    assert_eq!(path_in(reply), cached(1));
}

/// Push `transfer` and read it as a file of [`SESSION`].
fn push_in_session(bus: &mut FakeBus, transfer: &'static str) -> u32 {
    let serial = push(bus, transfer);
    let read = expect_read(bus, transfer);
    bus.reply(&read, &(file_in_session(),));
    bus.turn();
    serial
}

const NEXT: &str = "/org/bluez/obex/server/session0/transfer1";

#[test]
fn accepting_accepts_the_rest_of_the_session_unshown() {
    let mut bus = agent();
    let (_, request, _) = shown_from_phone(&mut bus);
    answer_with(&mut bus, request.id, Reply::Accept);
    bus.received();
    for (id, transfer) in [(2, NEXT), (3, "/org/bluez/obex/server/session0/transfer2")] {
        let serial = push_in_session(&mut bus, transfer);
        let messages = bus.received();
        let reply = answer(&messages, serial).expect("answered");
        assert!(reply.error_name().is_none());
        assert_eq!(path_in(reply), cached(id));
        assert!(seen(&mut bus).is_empty());
    }
    // Another session asks.
    let serial = push(&mut bus, TRANSFER2);
    let read = expect_read(&mut bus, TRANSFER2);
    let mut props = file("photo.jpg", 2048);
    let session = ObjectPath::from("/org/bluez/obex/server/session1");
    props.insert("Session".into(), Value::ObjectPath(session));
    bus.reply(&read, &(props,));
    bus.turn();
    let session = bus.expect_call("GetAll");
    bus.reply(&session, &(destination(PHONE),));
    bus.turn();
    assert!(matches!(seen(&mut bus).as_slice(), [Saw::Requested(_)]));
    assert!(answer(&bus.received(), serial).is_none());
}

#[test]
fn rejecting_still_asks_for_the_rest_of_the_session() {
    let mut bus = agent();
    let (_, request, _) = shown_from_phone(&mut bus);
    answer_with(&mut bus, request.id, Reply::Reject);
    let serial = push_in_session(&mut bus, NEXT);
    expect_session_read(&mut bus);
    assert!(answer(&bus.received(), serial).is_none());
}

#[test]
fn a_new_obexd_forgets_the_accepted_session() {
    let mut bus = agent();
    let (_, request, _) = shown_from_phone(&mut bus);
    answer_with(&mut bus, request.id, Reply::Accept);
    set_obexd(&mut bus.app, None);
    set_obexd(&mut bus.app, Some(BusName::new(OBEXD).unwrap()));
    let serial = push_in_session(&mut bus, NEXT);
    expect_session_read(&mut bus);
    assert!(answer(&bus.received(), serial).is_none());
}

#[test]
fn rejecting_answers_rejected() {
    let mut bus = agent();
    let (serial, request) = shown(&mut bus, TRANSFER);
    answer_with(&mut bus, request.id, Reply::Reject);
    let received = bus.received();
    assert_eq!(error_name(answer(&received, serial).unwrap()), REJECTED);
}

#[test]
fn an_answer_for_another_id_changes_nothing() {
    let mut bus = agent();
    let (serial, request) = shown(&mut bus, TRANSFER);
    answer_with(&mut bus, request.id + 1, Reply::Accept);
    assert!(answer(&bus.received(), serial).is_none());
    // Still open.
    answer_with(&mut bus, request.id, Reply::Accept);
    assert!(answer(&bus.received(), serial).is_some());
}

#[test]
fn an_answer_before_the_read_changes_nothing() {
    let mut bus = agent();
    let serial = push(&mut bus, TRANSFER);
    expect_read(&mut bus, TRANSFER);
    answer_with(&mut bus, 1, Reply::Accept);
    assert!(answer(&bus.received(), serial).is_none());
}

#[test]
fn a_failed_read_is_rejected_unshown() {
    let mut bus = agent();
    let serial = push(&mut bus, TRANSFER);
    let read = expect_read(&mut bus, TRANSFER);
    bus.error(&read, "org.freedesktop.DBus.Error.UnknownObject", "gone");
    bus.turn();
    assert_eq!(error_name(answer(&bus.received(), serial).unwrap()), REJECTED);
    assert!(seen(&mut bus).is_empty());
    // The slot is free again.
    shown(&mut bus, TRANSFER2);
}

#[test]
fn a_file_without_a_name_is_rejected_unshown() {
    let mut bus = agent();
    let serial = push(&mut bus, TRANSFER);
    let read = expect_read(&mut bus, TRANSFER);
    bus.reply(&read, &(PropMap::from([("Size".to_owned(), Value::U64(1))]),));
    bus.turn();
    assert_eq!(error_name(answer(&bus.received(), serial).unwrap()), REJECTED);
    assert!(seen(&mut bus).is_empty());
}

#[test]
fn only_obexd_may_call() {
    let mut bus = agent();
    let serial = bus.send(
        call_from(":1.99", "AuthorizePush").with_body(&(ObjectPath::from(TRANSFER),)),
    );
    bus.turn();
    let received = bus.received();
    assert_eq!(error_name(answer(&received, serial).unwrap()), ACCESS_DENIED);
    assert!(seen(&mut bus).is_empty());
}

#[test]
fn no_calls_are_taken_before_registration() {
    let mut bus = FakeBus::new();
    assert!(install(&mut bus.app, BusId::Session, BusId::Session));
    bus.turn();
    let serial = bus.send(
        call_from(OBEXD, "AuthorizePush").with_body(&(ObjectPath::from(TRANSFER),)),
    );
    bus.turn();
    assert_eq!(
        error_name(answer(&bus.received(), serial).unwrap()),
        ACCESS_DENIED
    );
}

#[test]
fn a_second_push_is_refused_while_one_is_open() {
    let mut bus = agent();
    let (first, request) = shown(&mut bus, TRANSFER);
    let second = push(&mut bus, TRANSFER2);
    let received = bus.received();
    assert_eq!(error_name(answer(&received, second).unwrap()), CANCELED);
    assert!(answer(&received, first).is_none());
    // The first is still open.
    answer_with(&mut bus, request.id, Reply::Accept);
    assert!(answer(&bus.received(), first).is_some());
}

#[test]
fn cancel_ends_the_shown_push() {
    let mut bus = agent();
    let (serial, request) = shown(&mut bus, TRANSFER);
    let cancel = send_empty(&mut bus, "Cancel");
    let received = bus.received();
    assert!(answer(&received, cancel).unwrap().error_name().is_none());
    assert_eq!(error_name(answer(&received, serial).unwrap()), CANCELED);
    assert_eq!(seen(&mut bus), vec![Saw::Cancelled(request.id)]);
    // A late answer is dropped.
    answer_with(&mut bus, request.id, Reply::Accept);
    assert!(bus.received().is_empty());
}

#[test]
fn cancel_during_the_read_shows_nothing() {
    let mut bus = agent();
    let serial = push(&mut bus, TRANSFER);
    let read = expect_read(&mut bus, TRANSFER);
    send_empty(&mut bus, "Cancel");
    assert_eq!(error_name(answer(&bus.received(), serial).unwrap()), CANCELED);
    // The read, late, shows nothing.
    bus.reply(&read, &(file("photo.jpg", 1),));
    bus.turn();
    assert!(seen(&mut bus).is_empty());
}

#[test]
fn release_ends_everything_and_stops_taking_calls() {
    let mut bus = agent();
    let (serial, request) = shown(&mut bus, TRANSFER);
    send_empty(&mut bus, "Release");
    assert_eq!(error_name(answer(&bus.received(), serial).unwrap()), CANCELED);
    assert_eq!(seen(&mut bus), vec![Saw::Cancelled(request.id)]);
    let again = push(&mut bus, TRANSFER2);
    assert_eq!(
        error_name(answer(&bus.received(), again).unwrap()),
        ACCESS_DENIED
    );
}

#[test]
fn a_new_obexd_drops_the_open_push() {
    let mut bus = agent();
    let (serial, request) = shown(&mut bus, TRANSFER);
    set_obexd(&mut bus.app, Some(BusName::new(":1.9").unwrap()));
    bus.turn();
    assert_eq!(error_name(answer(&bus.received(), serial).unwrap()), CANCELED);
    assert_eq!(seen(&mut bus), vec![Saw::Cancelled(request.id)]);
}

#[test]
fn a_lost_bus_ends_the_agent() {
    let mut bus = agent();
    let (_, request) = shown(&mut bus, TRANSFER);
    bus.app.signal(BusDisconnected {
        bus: BusId::Session,
    });
    bus.turn();
    assert_eq!(seen(&mut bus), vec![Saw::Cancelled(request.id)]);
    let agent = bus.app.resource::<Agent>();
    assert!(agent.export.is_none());
    assert!(agent.obexd.is_none());
    assert!(agent.active.is_none());
}

#[test]
fn a_wrong_signature_never_reaches_the_agent() {
    let mut bus = agent();
    let serial = bus.send(call_from(OBEXD, "AuthorizePush").with_body(&("not a path",)));
    bus.turn();
    let received = bus.received();
    assert!(answer(&received, serial).unwrap().error_name().is_some());
    assert!(seen(&mut bus).is_empty());
    assert!(bus.app.resource::<Agent>().active.is_none());
}

/// obexd tells `transfer`'s status.
fn status(bus: &mut FakeBus, transfer: &'static str, status: &str) {
    let changed = PropMap::from([("Status".to_owned(), Value::Str(status.into()))]);
    bus.send(
        Message::signal(
            transfer,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
        )
        .with_sender(OBEXD)
        .with_body(&(TRANSFER_IFACE, changed, Vec::<String>::new())),
    );
    bus.turn();
}

/// `photo.jpg` shown and accepted, with nothing seen since.
fn accepted(bus: &mut FakeBus) -> u64 {
    let (_, request, _) = shown_from_phone(bus);
    answer_with(bus, request.id, Reply::Accept);
    assert!(seen(bus).is_empty());
    request.id
}

#[test]
fn a_completed_file_is_received_once() {
    let mut bus = agent();
    let id = accepted(&mut bus);
    status(&mut bus, TRANSFER, "active");
    assert!(seen(&mut bus).is_empty());
    write(id);
    status(&mut bus, TRANSFER, "complete");
    assert_eq!(seen(&mut bus), vec![photo(id, "photo.jpg")]);
    assert!(folder().join("Downloads/photo.jpg").exists());
    assert!(!cached(id).exists());
    status(&mut bus, TRANSFER, "complete");
    assert!(seen(&mut bus).is_empty());
    std::fs::remove_dir_all(folder()).unwrap();
}

#[test]
fn a_file_that_cannot_be_moved_fails() {
    let mut bus = agent();
    let id = accepted(&mut bus);
    // Complete, but never written.
    status(&mut bus, TRANSFER, "complete");
    assert_eq!(seen(&mut bus), vec![no_photo(id)]);
    std::fs::remove_dir_all(folder()).unwrap();
}

#[test]
fn each_file_of_a_session_is_received() {
    let mut bus = agent();
    let first = accepted(&mut bus);
    write(first);
    status(&mut bus, TRANSFER, "complete");
    // The same object carries the session's next file.
    status(&mut bus, TRANSFER, "queued");
    push_in_session(&mut bus, TRANSFER);
    write(first + 1);
    status(&mut bus, TRANSFER, "active");
    status(&mut bus, TRANSFER, "complete");
    assert_eq!(
        seen(&mut bus),
        vec![
            photo(first, "photo.jpg"),
            photo(first + 1, "photo(1).jpg"),
        ]
    );
    std::fs::remove_dir_all(folder()).unwrap();
}

#[test]
fn an_error_fails_the_file() {
    let mut bus = agent();
    let id = accepted(&mut bus);
    status(&mut bus, TRANSFER, "active");
    status(&mut bus, TRANSFER, "error");
    assert_eq!(
        seen(&mut bus),
        vec![no_photo(id)]
    );
}

#[test]
fn a_file_without_a_status_fails_at_the_sessions_next() {
    let mut bus = agent();
    let id = accepted(&mut bus);
    push_in_session(&mut bus, TRANSFER);
    assert_eq!(
        seen(&mut bus),
        vec![no_photo(id)]
    );
}

#[test]
fn a_session_ending_fails_its_file() {
    let mut bus = agent();
    let id = accepted(&mut bus);
    bus.send(
        Message::signal(
            "/",
            "org.freedesktop.DBus.ObjectManager",
            "InterfacesRemoved",
        )
        .with_sender(OBEXD)
        .with_body(&(ObjectPath::from(TRANSFER), vec![TRANSFER_IFACE.to_owned()])),
    );
    bus.turn();
    assert_eq!(
        seen(&mut bus),
        vec![no_photo(id)]
    );
}

#[test]
fn a_lost_bus_fails_the_file() {
    let mut bus = agent();
    let id = accepted(&mut bus);
    bus.app.signal(BusDisconnected {
        bus: BusId::Session,
    });
    bus.turn();
    assert_eq!(
        seen(&mut bus),
        vec![no_photo(id)]
    );
}

#[test]
fn a_rejected_file_is_not_followed() {
    let mut bus = agent();
    let (_, request, _) = shown_from_phone(&mut bus);
    answer_with(&mut bus, request.id, Reply::Reject);
    status(&mut bus, TRANSFER, "complete");
    assert!(seen(&mut bus).is_empty());
}
