use dbus::fake::{FakeBus, UNIQUE};
use notifications::post::PostNotification;

use super::*;
use crate::notification::sender::tests::installed;

/// xdg-desktop-portal's connection: the owner of [`super::FRONTEND`].
const PORTAL: &str = ":1.9";

/// What reached the notifications panel: `(post or withdraw, app_id, id,
/// "group name: title")`.
#[derive(Default)]
struct Panel(Vec<(&'static str, String, String, String)>);
impl Resource for Panel {}

fn backend() -> FakeBus {
    let mut bus = FakeBus::new();
    bus.owners.insert(super::FRONTEND.into(), PORTAL.into());
    bus.app
        .init_resource::<Panel>()
        .system(|app: &mut App, p: &PostNotification| {
            let seen = (
                "post",
                p.app_id.clone(),
                p.id.clone(),
                format!("{}: {}", p.notification.app_name, p.notification.summary),
            );
            app.resource_mut::<Panel>().0.push(seen);
        })
        .system(|app: &mut App, w: &WithdrawNotification| {
            let seen = ("withdraw", w.app_id.clone(), w.id.clone(), String::new());
            app.resource_mut::<Panel>().0.push(seen);
        });
    bus.app.insert_resource(installed());
    assert!(install(&mut bus.app, BusId::Session));
    bus.turn();
    bus.received();
    bus
}

fn call(iface: &'static str, member: &'static str) -> Message {
    Message::method_call(PORTAL_PATH, member)
        .with_interface(iface)
        .with_destination(UNIQUE)
        .with_sender(PORTAL)
}

/// Sends `msg`, and returns the answer to it.
fn ask(bus: &mut FakeBus, msg: Message) -> Message {
    let serial = bus.send(msg);
    bus.turn();
    bus.received()
        .into_iter()
        .find(|m| m.reply_serial() == Some(serial))
        .expect("an answer")
}

fn property(bus: &mut FakeBus, name: &'static str) -> Value {
    let answer = ask(
        bus,
        call("org.freedesktop.DBus.Properties", "Get").with_body(&(IFACE, name)),
    );
    answer.body::<(Value,)>().expect("v").0
}

fn notification() -> Notification {
    Notification::from([
        ("title".to_owned(), Value::Str("New message".into())),
        ("body".to_owned(), Value::Str("Hi".into())),
        ("priority".to_owned(), Value::Str("high".into())),
    ])
}

#[test]
fn the_version_is_2_and_reply_with_text_is_supported() {
    let mut bus = backend();
    assert_eq!(property(&mut bus, "version"), Value::U32(2));
    let options = Notification::from([(
        "button-purpose".to_owned(),
        Value::from_typed(&vec!["im.reply-with-text".to_owned()]),
    )]);
    assert_eq!(
        property(&mut bus, "SupportedOptions"),
        Value::from_typed(&options)
    );
}

#[test]
fn adding_a_notification_is_answered() {
    let mut bus = backend();
    let answer = ask(
        &mut bus,
        call(IFACE, "AddNotification").with_body(&("org.example.Chat", "msg-1", notification())),
    );
    assert_eq!(answer.error_name(), None);
    assert!(answer.body::<()>().is_ok());
}

#[test]
fn removing_a_notification_is_answered() {
    let mut bus = backend();
    let answer = ask(
        &mut bus,
        call(IFACE, "RemoveNotification").with_body(&("org.example.Chat", "msg-1")),
    );
    assert_eq!(answer.error_name(), None);
}

#[test]
fn bad_arguments_are_refused() {
    let mut bus = backend();
    for (member, body) in [
        ("AddNotification", ("org.example.Chat", 7u32)),
        ("RemoveNotification", ("org.example.Chat", 7u32)),
    ] {
        let answer = ask(&mut bus, call(IFACE, member).with_body(&body));
        assert_eq!(
            answer.error_name().map(|n| n.as_str()),
            Some(INVALID_ARGS),
            "{member}"
        );
    }
}

fn panel(bus: &mut FakeBus) -> Vec<(&'static str, String, String, String)> {
    bus.app.tick();
    std::mem::take(&mut bus.app.resource_mut::<Panel>().0)
}

#[test]
fn adding_posts_the_card_under_the_key() {
    let mut bus = backend();
    ask(
        &mut bus,
        call(IFACE, "AddNotification").with_body(&("org.example.Chat", "msg-1", notification())),
    );
    assert_eq!(
        panel(&mut bus),
        [(
            "post",
            "org.example.Chat".to_owned(),
            "msg-1".to_owned(),
            "Chat: New message".to_owned()
        )]
    );
}

#[test]
fn removing_withdraws_the_card() {
    let mut bus = backend();
    ask(
        &mut bus,
        call(IFACE, "RemoveNotification").with_body(&("org.example.Chat", "msg-1")),
    );
    assert_eq!(
        panel(&mut bus),
        [(
            "withdraw",
            "org.example.Chat".to_owned(),
            "msg-1".to_owned(),
            String::new()
        )]
    );
}

#[test]
fn refused_calls_reach_nothing() {
    let mut bus = backend();
    ask(
        &mut bus,
        call(IFACE, "AddNotification").with_body(&("org.example.Chat", 7u32)),
    );
    assert_eq!(panel(&mut bus), []);
}

#[test]
fn a_notification_from_no_installed_app_is_refused() {
    let mut bus = backend();
    for app_id in ["", "org.example.Missing"] {
        let answer = ask(
            &mut bus,
            call(IFACE, "AddNotification").with_body(&(app_id, "msg-1", notification())),
        );
        assert_eq!(
            answer.error_name().map(|n| n.as_str()),
            Some(INVALID_ARGS),
            "{app_id:?}"
        );
    }
    assert_eq!(panel(&mut bus), []);
}

fn add_from(bus: &mut FakeBus, sender: &'static str) -> Message {
    let msg = call(IFACE, "AddNotification")
        .with_sender(sender)
        .with_body(&("org.example.Chat", "msg-1", notification()));
    ask(bus, msg)
}

fn portal_moved(bus: &mut FakeBus, old: &str, new: &str) {
    const DAEMON: &str = "org.freedesktop.DBus";
    bus.send(
        Message::signal("/org/freedesktop/DBus", DAEMON, "NameOwnerChanged")
            .with_sender(DAEMON)
            .with_body(&(super::FRONTEND, old, new)),
    );
    bus.turn();
}

#[test]
fn only_xdg_desktop_portal_may_call() {
    let mut bus = backend();
    let remove = call(IFACE, "RemoveNotification")
        .with_sender(":1.42")
        .with_body(&("org.example.Chat", "msg-1"));
    for answer in [add_from(&mut bus, ":1.42"), ask(&mut bus, remove)] {
        assert_eq!(answer.error_name().map(|n| n.as_str()), Some(ACCESS_DENIED));
    }
    assert_eq!(panel(&mut bus), []);
}

#[test]
fn anyone_may_read_the_version() {
    let mut bus = backend();
    let msg = call("org.freedesktop.DBus.Properties", "Get")
        .with_sender(":1.42")
        .with_body(&(IFACE, "version"));
    assert_eq!(
        ask(&mut bus, msg).body::<(Value,)>().unwrap().0,
        Value::U32(2)
    );
}

#[test]
fn a_restarted_portal_is_followed() {
    let mut bus = backend();
    portal_moved(&mut bus, PORTAL, "");
    let answer = add_from(&mut bus, PORTAL);
    assert_eq!(answer.error_name().map(|n| n.as_str()), Some(ACCESS_DENIED));

    portal_moved(&mut bus, "", ":1.77");
    assert_eq!(add_from(&mut bus, ":1.77").error_name(), None);
    assert_eq!(panel(&mut bus).len(), 1);
}

fn press(bus: &mut FakeBus, app_id: &str, action: &str, target: Option<Value>) -> Vec<Message> {
    press_with(bus, app_id, action, target, None)
}

/// Presses with the compositor's activation token `token`.
fn press_with(
    bus: &mut FakeBus,
    app_id: &str,
    action: &str,
    target: Option<Value>,
    token: Option<&str>,
) -> Vec<Message> {
    send(bus, app_id, action, target, token, None)
}

/// Sends `text` as a reply, through the reply button's `action`.
fn reply(
    bus: &mut FakeBus,
    action: &str,
    target: Option<Value>,
    token: Option<&str>,
    text: &str,
) -> Vec<Message> {
    send(bus, "org.example.Chat", action, target, token, Some(text))
}

fn send(
    bus: &mut FakeBus,
    app_id: &str,
    action: &str,
    target: Option<Value>,
    token: Option<&str>,
    response: Option<&str>,
) -> Vec<Message> {
    bus.app.signal(PortalActionInvoked {
        app_id: app_id.into(),
        id: "msg-1".into(),
        action: action.into(),
        target,
        activation_token: token.map(str::to_owned),
        response: response.map(str::to_owned),
    });
    bus.turn();
    bus.received()
}

fn named<'a>(sent: &'a [Message], member: &str) -> Option<&'a Message> {
    sent.iter()
        .find(|m| m.member().map(|m| m.as_str()) == Some(member))
}

fn sent_to(m: &Message) -> (Option<&str>, Option<&str>, Option<&str>) {
    (
        m.destination().map(|d| d.as_str()),
        m.path().map(|p| p.as_str()),
        m.interface().map(|i| i.as_str()),
    )
}

#[test]
fn a_pressed_app_action_is_activated_on_the_app() {
    let mut bus = backend();
    for target in [Some(Value::Str("hi".into())), None] {
        let sent = press(&mut bus, "org.example.Chat", "app.reply", target.clone());
        let call = named(&sent, "ActivateAction").expect("ActivateAction");
        assert_eq!(
            sent_to(call),
            (
                Some("org.example.Chat"),
                Some("/org/example/Chat"),
                Some(APPLICATION)
            )
        );
        assert_eq!(
            call.body::<(String, Vec<Value>, HashMap<String, Value>)>()
                .unwrap(),
            ("reply".into(), target.into_iter().collect(), HashMap::new())
        );
        assert!(named(&sent, "ActionInvoked").is_none());
        assert!(named(&sent, "Activate").is_none());
    }
}

#[test]
fn a_dash_in_the_app_id_is_an_underscore_in_its_path() {
    let mut bus = backend();
    let sent = press(&mut bus, "org.example.my-chat", "app.open", None);
    let call = named(&sent, "ActivateAction").expect("ActivateAction");
    assert_eq!(sent_to(call).1, Some("/org/example/my_chat"));
}

#[test]
fn any_other_action_is_emitted_and_the_app_activated() {
    let mut bus = backend();
    for target in [Some(Value::Str("hi".into())), None] {
        let sent = press(&mut bus, "org.example.Chat", "win.reply", target.clone());
        let signal = named(&sent, "ActionInvoked").expect("ActionInvoked");
        assert_eq!(signal.path().map(|p| p.as_str()), Some(PORTAL_PATH));
        assert_eq!(signal.interface().map(|i| i.as_str()), Some(IFACE));
        assert_eq!(
            signal
                .body::<(String, String, String, Vec<Value>)>()
                .unwrap(),
            (
                "org.example.Chat".into(),
                "msg-1".into(),
                "win.reply".into(),
                target.into_iter().collect()
            )
        );
        let call = named(&sent, "Activate").expect("Activate");
        assert_eq!(
            sent_to(call),
            (
                Some("org.example.Chat"),
                Some("/org/example/Chat"),
                Some(APPLICATION)
            )
        );
        assert_eq!(
            call.body::<(HashMap<String, Value>,)>().unwrap(),
            (HashMap::new(),)
        );
        assert!(named(&sent, "ActivateAction").is_none());
    }
}

fn with_token(token: &str) -> HashMap<String, Value> {
    HashMap::from([
        ("activation-token".to_owned(), Value::Str(token.into())),
        ("desktop-startup-id".to_owned(), Value::Str(token.into())),
    ])
}

#[test]
fn an_app_action_carries_the_activation_token() {
    let mut bus = backend();
    let sent = press_with(
        &mut bus,
        "org.example.Chat",
        "app.open",
        None,
        Some("tok-1"),
    );
    let call = named(&sent, "ActivateAction").expect("ActivateAction");
    let (_, _, platform_data) = call
        .body::<(String, Vec<Value>, HashMap<String, Value>)>()
        .unwrap();
    assert_eq!(platform_data, with_token("tok-1"));
}

#[test]
fn any_other_action_carries_the_activation_token() {
    let mut bus = backend();
    let target = Value::Str("hi".into());
    let sent = press_with(
        &mut bus,
        "org.example.Chat",
        "win.reply",
        Some(target.clone()),
        Some("tok-1"),
    );
    let call = named(&sent, "Activate").expect("Activate");
    assert_eq!(
        call.body::<(HashMap<String, Value>,)>().unwrap(),
        (with_token("tok-1"),)
    );
    let signal = named(&sent, "ActionInvoked").expect("ActionInvoked");
    let (_, _, _, parameter) = signal
        .body::<(String, String, String, Vec<Value>)>()
        .unwrap();
    let data = HashMap::from([("activation-token".to_owned(), Value::Str("tok-1".into()))]);
    assert_eq!(parameter, [target, Value::from_typed(&data)]);
}

fn hi() -> Value {
    Value::Str("hi".into())
}

fn text(t: &str) -> Value {
    Value::Str(t.into())
}

#[test]
fn a_reply_to_an_app_action_follows_its_target() {
    let mut bus = backend();
    for (target, expected) in [
        (Some(hi()), vec![hi(), text("on my way")]),
        (None, vec![text("on my way")]),
    ] {
        let sent = reply(&mut bus, "app.reply", target, Some("tok-1"), "on my way");
        let call = named(&sent, "ActivateAction").expect("ActivateAction");
        assert_eq!(
            call.body::<(String, Vec<Value>, HashMap<String, Value>)>()
                .unwrap(),
            ("reply".into(), expected, with_token("tok-1"))
        );
        assert!(named(&sent, "ActionInvoked").is_none());
    }
}

#[test]
fn a_reply_to_any_other_action_is_last_after_the_platform_data() {
    let mut bus = backend();
    let token = HashMap::from([("activation-token".to_owned(), text("tok-1"))]);
    let none: HashMap<String, Value> = HashMap::new();
    for (target, tok, data) in [
        (Some(hi()), Some("tok-1"), &token),
        (None, Some("tok-1"), &token),
        (Some(hi()), None, &none),
    ] {
        let sent = reply(&mut bus, "reply", target.clone(), tok, "on my way");
        let signal = named(&sent, "ActionInvoked").expect("ActionInvoked");
        let (_, _, action, parameter) = signal
            .body::<(String, String, String, Vec<Value>)>()
            .unwrap();
        assert_eq!(action, "reply");
        let mut expected: Vec<Value> = target.into_iter().collect();
        expected.push(Value::from_typed(data));
        expected.push(text("on my way"));
        assert_eq!(parameter, expected);
    }
}

#[test]
fn a_reply_does_not_bring_the_app_up() {
    let mut bus = backend();
    let sent = reply(&mut bus, "reply", None, Some("tok-1"), "on my way");
    assert!(named(&sent, "ActionInvoked").is_some());
    assert!(named(&sent, "Activate").is_none());
}
