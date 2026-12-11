use dbus::fake::{FakeBus, UNIQUE};

use super::*;
use crate::bus::interface::{AGENT_IFACE, OBEX, TRANSFER_IFACE};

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
}

fn agent() -> FakeBus {
    let mut bus = FakeBus::new();
    assert!(install(&mut bus.app, BusId::Session));
    bus.app
        .init_resource::<Seen>()
        .system(|app: &mut App, e: &PushRequested| {
            app.resource_mut::<Seen>()
                .0
                .push(Saw::Requested(e.0.clone()));
        })
        .system(|app: &mut App, e: &PushCancelled| {
            app.resource_mut::<Seen>().0.push(Saw::Cancelled(e.id));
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
        })]
    );
    assert!(answer(&bus.received(), serial).is_none());
}

#[test]
fn accepting_answers_the_bare_name() {
    let mut bus = agent();
    let (serial, request) = shown(&mut bus, TRANSFER);
    answer_with(&mut bus, request.id, Reply::Accept);
    let received = bus.received();
    let reply = answer(&received, serial).expect("answered");
    assert!(reply.error_name().is_none());
    assert_eq!(reply.body::<(String,)>().unwrap().0, "photo.jpg");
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
    assert!(install(&mut bus.app, BusId::Session));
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
