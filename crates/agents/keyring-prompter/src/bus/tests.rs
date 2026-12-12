use dbus::fake::{FakeBus, UNIQUE};

use super::*;

const DAEMON: &str = ":1.5";
const OTHER: &str = ":1.6";
const CALLBACK: &str = "/org/gnome/keyring/Prompt/p1";

/// The prompts shown and closed, in order.
#[derive(Default)]
struct Seen {
    shown: Vec<PromptShown>,
    closed: Vec<u64>,
}
impl Resource for Seen {}

fn prompter() -> FakeBus {
    let mut bus = FakeBus::new();
    assert!(install(&mut bus.app, BusId::Session));
    bus.app
        .init_resource::<Seen>()
        .system(|app, e: &PromptShown| app.resource_mut::<Seen>().shown.push(e.clone()))
        .system(|app, e: &PromptClosed| app.resource_mut::<Seen>().closed.push(e.id));
    bus.turn();
    let name = bus.expect_call("RequestName");
    let (requested, flags) = name.body::<(String, u32)>().unwrap();
    assert_eq!(requested, PROMPTER_NAME);
    assert_eq!(flags, NameFlags::REPLACE_EXISTING.0);
    bus.received();
    bus
}

fn call(sender: &'static str, member: &'static str) -> Message {
    Message::method_call(PROMPTER_PATH, member)
        .with_interface(PROMPTER_IFACE)
        .with_destination(UNIQUE)
        .with_sender(sender)
}

fn begin(bus: &mut FakeBus, sender: &'static str, path: &'static str) -> u32 {
    let serial = bus.send(call(sender, "BeginPrompting").with_body(&(ObjectPath::from(path),)));
    bus.turn();
    serial
}

fn perform(
    bus: &mut FakeBus,
    sender: &'static str,
    kind: &str,
    props: PropMap,
    exchange: &str,
) -> u32 {
    let serial = bus.send(call(sender, "PerformPrompt").with_body(&(
        ObjectPath::from(CALLBACK),
        kind,
        props,
        exchange,
    )));
    bus.turn();
    serial
}

fn stop_prompting(bus: &mut FakeBus, sender: &'static str) -> u32 {
    let serial = bus.send(call(sender, "StopPrompting").with_body(&(ObjectPath::from(CALLBACK),)));
    bus.turn();
    serial
}

fn answer(received: &[Message], serial: u32) -> &Message {
    received
        .iter()
        .find(|m| m.reply_serial() == Some(serial))
        .unwrap_or_else(|| panic!("no answer to {serial}"))
}

fn error_name(m: &Message) -> &str {
    m.error_name().map_or("", |n| n.as_str())
}

/// The calls to the client's callback, in order: (member, destination,
/// path, message).
fn callbacks(received: &[Message]) -> Vec<&Message> {
    received
        .iter()
        .filter(|m| m.interface().is_some_and(|i| i.as_str() == CALLBACK_IFACE))
        .collect()
}

type Ready = (String, PropMap, String);

/// The daemon's side of the exchange, and its first message.
fn daemon_exchange() -> (Exchange, String) {
    let exchange = Exchange::new().unwrap();
    let text = exchange.begin();
    (exchange, text)
}

/// Begun and given the turn: the `PromptReady` it got.
fn begun(bus: &mut FakeBus, sender: &'static str) -> (Message, Ready) {
    begin(bus, sender, CALLBACK);
    let received = bus.received();
    let ready = callbacks(&received)
        .into_iter()
        .find(|m| m.member().unwrap().as_str() == "PromptReady")
        .cloned()
        .expect("PromptReady");
    let body = ready.body::<Ready>().unwrap();
    (ready, body)
}

fn props(entries: &[(&str, Value)]) -> PropMap {
    entries
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn text(s: &str) -> Value {
    Value::Str(s.into())
}

fn seen(bus: &FakeBus) -> (Vec<PromptShown>, Vec<u64>) {
    let s = bus.app.resource::<Seen>();
    (s.shown.clone(), s.closed.clone())
}

fn answer_with(bus: &mut FakeBus, answer: Answer, choice_chosen: bool) {
    let id = bus.app.resource::<Prompter>().active.as_ref().unwrap().id;
    bus.app.signal(PromptAnswered {
        id,
        answer,
        choice_chosen,
    });
    bus.turn();
}

#[test]
fn the_turn_comes_with_the_prompters_public_key() {
    let mut bus = prompter();
    let serial = begin(&mut bus, DAEMON, CALLBACK);
    let received = bus.received();
    assert!(answer(&received, serial).error_name().is_none());
    let ready = callbacks(&received);
    assert_eq!(ready.len(), 1);
    let ready = ready[0];
    assert_eq!(ready.member().unwrap().as_str(), "PromptReady");
    assert_eq!(ready.destination().unwrap().as_str(), DAEMON);
    assert_eq!(ready.path().unwrap().as_str(), CALLBACK);
    let (reply, properties, exchange) = ready.body::<Ready>().unwrap();
    assert_eq!(reply, "");
    assert!(properties.is_empty());
    assert!(exchange.starts_with("[sx-aes-1]\npublic="));
}

/// The whole of an unlock, as oo7 plays it: the password reaches the
/// daemon, encrypted, and decrypts there.
#[test]
fn a_password_reaches_the_daemon() {
    let mut bus = prompter();
    let (ready, (_, _, first)) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (mut daemon, offer) = daemon_exchange();
    daemon.receive(&first).unwrap();
    let serial = perform(
        &mut bus,
        DAEMON,
        "password",
        props(&[
            ("title", text("Unlock Keyring")),
            ("message", text("Authentication required")),
            ("description", text("An application wants access")),
            ("continue-label", text("Unlock")),
        ]),
        &offer,
    );
    let received = bus.received();
    assert!(answer(&received, serial).error_name().is_none());
    let (shown, _) = seen(&bus);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].kind, Kind::Password);
    assert_eq!(shown[0].properties.message, "Authentication required");
    assert_eq!(shown[0].properties.continue_label, "Unlock");

    answer_with(
        &mut bus,
        Answer::Password(Secret::from("hunter2".to_owned())),
        false,
    );
    let received = bus.received();
    let ready = callbacks(&received);
    assert_eq!(ready.len(), 1);
    let (reply, properties, exchange) = ready[0].body::<Ready>().unwrap();
    assert_eq!(reply, "yes");
    assert!(properties.is_empty(), "no checkbox, no changed properties");
    assert_eq!(crate::exchange::tests_open(&daemon, &exchange), b"hunter2");
}

#[test]
fn a_cancel_says_no_without_a_secret() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (_, offer) = daemon_exchange();
    perform(&mut bus, DAEMON, "password", PropMap::new(), &offer);
    bus.received();
    answer_with(&mut bus, Answer::No, false);
    let received = bus.received();
    let (reply, _, exchange) = callbacks(&received)[0].body::<Ready>().unwrap();
    assert_eq!(reply, "no");
    assert!(!exchange.contains("secret="));
}

#[test]
fn a_confirm_answers_yes_with_the_checkbox() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (_, offer) = daemon_exchange();
    perform(
        &mut bus,
        DAEMON,
        "confirm",
        props(&[
            ("choice-label", text("Remember")),
            ("choice-chosen", Value::Bool(false)),
        ]),
        &offer,
    );
    assert_eq!(seen(&bus).0[0].kind, Kind::Confirm);
    bus.received();
    answer_with(&mut bus, Answer::Yes, true);
    let received = bus.received();
    let (reply, properties, exchange) = callbacks(&received)[0].body::<Ready>().unwrap();
    assert_eq!(reply, "yes");
    assert_eq!(properties.get_as::<bool>("choice-chosen"), Some(Ok(true)));
    assert!(!exchange.contains("secret="));
}

/// gcr wraps property values in a second variant; both forms read.
#[test]
fn double_wrapped_properties_read() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (_, offer) = daemon_exchange();
    perform(
        &mut bus,
        DAEMON,
        "password",
        props(&[
            ("message", Value::Variant(Box::new(text("Twice")))),
            ("password-new", Value::Variant(Box::new(Value::Bool(true)))),
        ]),
        &offer,
    );
    let shown = &seen(&bus).0[0].properties;
    assert_eq!(shown.message, "Twice");
    assert!(shown.password_new);
}

/// A wrong password: the same client prompts again, with a warning; the
/// properties it sent before still hold.
#[test]
fn properties_last_across_prompts() {
    let mut bus = prompter();
    let (ready, (_, _, first)) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (mut daemon, offer) = daemon_exchange();
    daemon.receive(&first).unwrap();
    perform(
        &mut bus,
        DAEMON,
        "password",
        props(&[("message", text("Authentication required"))]),
        &offer,
    );
    answer_with(
        &mut bus,
        Answer::Password(Secret::from("wrong".to_owned())),
        false,
    );
    let received = bus.received();
    let ready = callbacks(&received)[0].clone();
    bus.reply(&ready, &());
    let serial = perform(
        &mut bus,
        DAEMON,
        "password",
        props(&[("warning", text("The unlock password was incorrect"))]),
        &offer,
    );
    assert!(answer(&bus.received(), serial).error_name().is_none());
    let shown = seen(&bus).0;
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0].id, shown[1].id, "the same prompt");
    assert_eq!(shown[1].properties.message, "Authentication required");
    assert_eq!(
        shown[1].properties.warning,
        "The unlock password was incorrect"
    );
    answer_with(
        &mut bus,
        Answer::Password(Secret::from("right".to_owned())),
        false,
    );
    let received = bus.received();
    let (_, _, exchange) = callbacks(&received)[0].body::<Ready>().unwrap();
    assert_eq!(crate::exchange::tests_open(&daemon, &exchange), b"right");
}

/// oo7 sends `PerformPrompt` from its `PromptReady` handler: before the
/// reply to it.
#[test]
fn a_prompt_may_come_before_the_ready_reply() {
    let mut bus = prompter();
    begun(&mut bus, DAEMON);
    let (_, offer) = daemon_exchange();
    let serial = perform(&mut bus, DAEMON, "password", PropMap::new(), &offer);
    assert!(answer(&bus.received(), serial).error_name().is_none());
    assert_eq!(seen(&bus).0.len(), 1);
}

#[test]
fn stopping_closes_the_dialog_and_says_done() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (_, offer) = daemon_exchange();
    perform(&mut bus, DAEMON, "password", PropMap::new(), &offer);
    let id = seen(&bus).0[0].id;
    bus.received();
    let serial = stop_prompting(&mut bus, DAEMON);
    let received = bus.received();
    assert!(answer(&received, serial).error_name().is_none());
    assert_eq!(seen(&bus).1, [id]);
    let done = callbacks(&received);
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].member().unwrap().as_str(), "PromptDone");
    assert_eq!(done[0].destination().unwrap().as_str(), DAEMON);
}

/// One prompts at a time: the second waits, and gets the turn when the
/// first stops.
#[test]
fn clients_take_turns() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    begin(&mut bus, OTHER, CALLBACK);
    assert!(callbacks(&bus.received()).is_empty(), "the second waits");
    let (_, offer) = daemon_exchange();
    let serial = perform(&mut bus, OTHER, "password", PropMap::new(), &offer);
    let received = bus.received();
    assert_eq!(
        error_name(answer(&received, serial)),
        FAILED,
        "not its turn"
    );

    stop_prompting(&mut bus, DAEMON);
    let received = bus.received();
    let ready = callbacks(&received)
        .into_iter()
        .find(|m| m.member().unwrap().as_str() == "PromptReady")
        .expect("the second's turn");
    assert_eq!(ready.destination().unwrap().as_str(), OTHER);
}

#[test]
fn beginning_twice_is_refused() {
    let mut bus = prompter();
    begun(&mut bus, DAEMON);
    let serial = begin(&mut bus, DAEMON, CALLBACK);
    assert_eq!(error_name(answer(&bus.received(), serial)), FAILED);
    // Another callback of the same client is another prompt.
    let serial = begin(&mut bus, DAEMON, "/other");
    assert!(answer(&bus.received(), serial).error_name().is_none());
}

#[test]
fn bad_prompts_are_refused_without_showing() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (_, offer) = daemon_exchange();
    let serial = perform(&mut bus, DAEMON, "pin", PropMap::new(), &offer);
    assert_eq!(error_name(answer(&bus.received(), serial)), INVALID_ARGS);
    let serial = perform(&mut bus, DAEMON, "password", PropMap::new(), "nonsense");
    assert_eq!(error_name(answer(&bus.received(), serial)), INVALID_ARGS);
    assert!(seen(&bus).0.is_empty());
    // Still its turn: a good one shows.
    perform(&mut bus, DAEMON, "password", PropMap::new(), &offer);
    assert_eq!(seen(&bus).0.len(), 1);
}

#[test]
fn a_second_prompt_while_one_shows_is_refused() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (_, offer) = daemon_exchange();
    perform(&mut bus, DAEMON, "password", PropMap::new(), &offer);
    let serial = perform(&mut bus, DAEMON, "password", PropMap::new(), &offer);
    assert_eq!(error_name(answer(&bus.received(), serial)), FAILED);
    assert_eq!(seen(&bus).0.len(), 1);
}

#[test]
fn only_the_client_itself_stops_its_prompt() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (_, offer) = daemon_exchange();
    perform(&mut bus, DAEMON, "password", PropMap::new(), &offer);
    stop_prompting(&mut bus, OTHER);
    assert!(seen(&bus).1.is_empty());
    assert!(
        callbacks(&bus.received()).is_empty(),
        "no PromptDone to anyone"
    );
}

/// A client that leaves: its prompt closes, no `PromptDone`, and the
/// next gets the turn.
#[test]
fn a_client_leaving_hands_the_turn_on() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (_, offer) = daemon_exchange();
    perform(&mut bus, DAEMON, "password", PropMap::new(), &offer);
    let id = seen(&bus).0[0].id;
    begin(&mut bus, OTHER, CALLBACK);
    bus.received();
    bus.send(
        Message::signal(
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameOwnerChanged",
        )
        .with_sender("org.freedesktop.DBus")
        .with_body(&(DAEMON, DAEMON, "")),
    );
    bus.turn();
    assert_eq!(seen(&bus).1, [id]);
    let received = bus.received();
    let calls = callbacks(&received);
    assert_eq!(calls.len(), 1, "no PromptDone, the next one's turn");
    assert_eq!(calls[0].member().unwrap().as_str(), "PromptReady");
    assert_eq!(calls[0].destination().unwrap().as_str(), OTHER);
}

/// A callback that fails `PromptReady` loses the turn, with no
/// `PromptDone`.
#[test]
fn a_failed_ready_loses_the_turn() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    begin(&mut bus, OTHER, CALLBACK);
    bus.received();
    bus.error(&ready, "org.freedesktop.DBus.Error.UnknownMethod", "gone");
    bus.turn();
    let received = bus.received();
    let calls = callbacks(&received);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].member().unwrap().as_str(), "PromptReady");
    assert_eq!(calls[0].destination().unwrap().as_str(), OTHER);
}

/// An answer for a prompt no longer shown goes nowhere.
#[test]
fn a_late_answer_is_dropped() {
    let mut bus = prompter();
    let (ready, _) = begun(&mut bus, DAEMON);
    bus.reply(&ready, &());
    let (_, offer) = daemon_exchange();
    perform(&mut bus, DAEMON, "password", PropMap::new(), &offer);
    let id = seen(&bus).0[0].id;
    stop_prompting(&mut bus, DAEMON);
    bus.received();
    bus.app.signal(PromptAnswered {
        id,
        answer: Answer::Yes,
        choice_chosen: false,
    });
    bus.turn();
    assert!(callbacks(&bus.received()).is_empty());
}

/// gcr's own client, prompting through this prompter: a password, then a
/// confirm with a checkbox, each answered here. What gcr prints is what
/// it decrypted and read back.
const GCR_CLIENT: &str = r#"
import gi
gi.require_version("Gcr", "4")
from gi.repository import Gcr
p = Gcr.SystemPrompt.open(10, None)
p.set_message("Authentication required")
p.set_description("An application wants access")
print(p.password_run(None))
p.set_message("Allow?")
p.set_choice_label("Remember")
p.set_choice_chosen(False)
print(int(p.confirm_run(None) == Gcr.PromptReply.CONTINUE), p.get_choice_chosen())
p.close()
"#;

/// The real thing, against gcr's C implementation of the client side and
/// of the secret exchange. Needs a session bus of its own, Python and
/// gcr 4's introspection data:
///
/// ```sh
/// dbus-run-session -- cargo test -p keyring-prompter -- --ignored gcr
/// ```
#[test]
#[ignore = "needs a private session bus, Python and gcr 4"]
fn gcr_prompts_through_it() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let mut app = App::new();
    app.add_module(RingModule::default())
        .add_module(DBusModule::new().session());
    assert!(install(&mut app, BusId::Session));
    app.system(|app, e: &PromptShown| {
        let answer = match e.kind {
            Kind::Password => Answer::Password(Secret::from("hunter2".to_owned())),
            Kind::Confirm => Answer::Yes,
        };
        app.signal(PromptAnswered {
            id: e.id,
            answer,
            choice_chosen: true,
        });
    });
    let mut client = Command::new("python3")
        .args(["-I", "-c", GCR_CLIENT])
        .stdout(Stdio::piped())
        .spawn()
        .expect("python3");
    let end = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = client.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < end, "gcr's client hung");
        let timer = app
            .resource_mut::<Ring>()
            .timeout(Duration::from_millis(20));
        loop {
            app.tick();
            Ring::turn(&mut app);
            if app.resource_mut::<Ring>().finish(timer).is_some() {
                break;
            }
        }
    };
    let out = client.wait_with_output().unwrap();
    assert!(status.success(), "gcr's client failed");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "hunter2\n1 True\n");
}
