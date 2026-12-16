use dbus::fake::{FakeBus, UNIQUE};

use super::*;

/// xdg-desktop-portal's connection: the owner of [`crate::FRONTEND`].
const PORTAL: &str = ":1.9";
const H1: &str = "/org/freedesktop/portal/desktop/request/1_9/t1";
const H2: &str = "/org/freedesktop/portal/desktop/request/1_9/t2";

/// What the bus side told the sheet.
#[derive(Default)]
struct Told {
    requested: Vec<Chooser>,
    updated: Vec<(String, Vec<String>)>,
    closed: Vec<String>,
}
impl Resource for Told {}

fn backend() -> FakeBus {
    let mut bus = FakeBus::new();
    bus.owners.insert(crate::FRONTEND.into(), PORTAL.into());
    assert!(install(&mut bus.app, BusId::Session));
    bus.app.init_resource::<Told>();
    bus.app
        .system(|app: &mut App, e: &ChooserRequested| {
            app.resource_mut::<Told>().requested.push(e.0.clone());
        })
        .system(|app: &mut App, e: &ChoicesUpdated| {
            app.resource_mut::<Told>()
                .updated
                .push((e.handle.clone(), e.choices.clone()));
        })
        .system(|app: &mut App, e: &ChooserClosed| {
            app.resource_mut::<Told>().closed.push(e.handle.clone());
        });
    bus.turn();
    bus.received();
    bus
}

fn options() -> Options {
    Options::from([
        (
            "last_choice".to_owned(),
            Value::Str("org.gnome.Loupe".into()),
        ),
        ("content_type".to_owned(), Value::Str("image/png".into())),
        (
            "uri".to_owned(),
            Value::Str("file:///home/me/photo.png".into()),
        ),
        ("modal".to_owned(), Value::Bool(true)),
    ])
}

fn call(path: &'static str, iface: &'static str, member: &'static str) -> Message {
    Message::method_call(path, member)
        .with_interface(iface)
        .with_destination(UNIQUE)
        .with_sender(PORTAL)
}

fn choose(bus: &mut FakeBus, handle: &'static str, choices: &[&str]) -> u32 {
    let choices: Vec<String> = choices.iter().map(|c| c.to_string()).collect();
    let serial = bus.send(call(PORTAL_PATH, IFACE, "ChooseApplication").with_body(&(
        ObjectPath::from(handle),
        "org.example.App",
        "wayland:abc",
        choices,
        options(),
    )));
    bus.turn();
    serial
}

fn close(bus: &mut FakeBus, handle: &'static str) -> u32 {
    let serial = bus.send(call(handle, REQUEST_IFACE, "Close"));
    bus.turn();
    serial
}

fn update(bus: &mut FakeBus, handle: &'static str, choices: &[String]) -> u32 {
    let serial = bus.send(
        call(PORTAL_PATH, IFACE, "UpdateChoices")
            .with_body(&(ObjectPath::from(handle), choices.to_vec())),
    );
    bus.turn();
    serial
}

fn answer_with(bus: &mut FakeBus, handle: &str, choice: Option<&str>) {
    bus.app.signal(ChooserAnswered {
        handle: handle.into(),
        choice: choice.map(Into::into),
    });
    bus.turn();
}

/// The answer to the call with `serial`, if any.
fn answer(received: &[Message], serial: u32) -> Option<&Message> {
    received.iter().find(|m| m.reply_serial() == Some(serial))
}

/// `ChooseApplication`'s response and results.
fn response(received: &[Message], serial: u32) -> (u32, Options) {
    answer(received, serial)
        .expect("an answer")
        .body::<(u32, Options)>()
        .expect("ua{sv}")
}

fn error_name(m: &Message) -> &str {
    m.error_name().map_or("", |n| n.as_str())
}

fn told(bus: &FakeBus) -> &Told {
    bus.app.resource::<Told>()
}

#[test]
fn the_version_is_2() {
    let mut bus = backend();
    let serial = bus.send(
        call(PORTAL_PATH, "org.freedesktop.DBus.Properties", "Get").with_body(&(IFACE, "version")),
    );
    bus.turn();
    let received = bus.received();
    let (version,) = answer(&received, serial)
        .expect("an answer")
        .body::<(Value,)>()
        .expect("v");
    assert_eq!(version, Value::U32(2));
}

#[test]
fn a_call_is_decoded() {
    let chooser = Chooser::from_args((
        ObjectPath::from(H1),
        "org.example.App".into(),
        "wayland:abc".into(),
        vec!["org.gnome.Loupe".into(), "org.gimp.GIMP".into()],
        options(),
    ));
    assert_eq!(
        chooser,
        Chooser {
            handle: H1.into(),
            app_id: "org.example.App".into(),
            choices: vec!["org.gnome.Loupe".into(), "org.gimp.GIMP".into()],
            last_choice: Some("org.gnome.Loupe".into()),
            content_type: Some("image/png".into()),
            filename: None,
            uri: Some("file:///home/me/photo.png".into()),
        }
    );
}

#[test]
fn the_filename_and_uri_are_kept_and_empty_options_are_none() {
    let options = Options::from([
        ("filename".to_owned(), Value::Str("photo.png".into())),
        ("uri".to_owned(), Value::Str("file:///x".into())),
        ("last_choice".to_owned(), Value::Str(String::new())),
    ]);
    let chooser = Chooser::from_args((
        ObjectPath::from(H1),
        String::new(),
        String::new(),
        Vec::new(),
        options,
    ));
    assert_eq!(chooser.filename.as_deref(), Some("photo.png"));
    assert_eq!(chooser.uri.as_deref(), Some("file:///x"));
    assert_eq!(chooser.last_choice, None);
    assert_eq!(chooser.content_type, None);
}

#[test]
fn a_call_is_shown_and_kept_unanswered() {
    let mut bus = backend();
    let serial = choose(&mut bus, H1, &["org.gnome.Loupe"]);
    assert!(answer(&bus.received(), serial).is_none());
    assert_eq!(told(&bus).requested.len(), 1);
    assert_eq!(told(&bus).requested[0].handle, H1);
}

#[test]
fn choosing_answers_with_the_choice() {
    let mut bus = backend();
    let serial = choose(&mut bus, H1, &["org.gnome.Loupe", "org.gimp.GIMP"]);
    bus.received();

    // Another handle changes nothing.
    answer_with(&mut bus, H2, Some("org.gimp.GIMP"));
    assert!(answer(&bus.received(), serial).is_none());

    answer_with(&mut bus, H1, Some("org.gimp.GIMP"));
    let (code, results) = response(&bus.received(), serial);
    assert_eq!(code, SUCCESS);
    assert_eq!(results["choice"], Value::Str("org.gimp.GIMP".into()));
}

#[test]
fn cancelling_answers_cancelled() {
    let mut bus = backend();
    let serial = choose(&mut bus, H1, &["org.gnome.Loupe"]);
    bus.received();
    answer_with(&mut bus, H1, None);
    assert_eq!(
        response(&bus.received(), serial),
        (CANCELLED, Options::new())
    );
}

#[test]
fn an_answered_request_leaves_the_bus() {
    let mut bus = backend();
    choose(&mut bus, H1, &["org.gnome.Loupe"]);
    answer_with(&mut bus, H1, None);
    bus.received();

    let serial = close(&mut bus, H1);
    let received = bus.received();
    assert_eq!(
        answer(&received, serial).unwrap().kind(),
        MessageKind::Error
    );
    assert!(told(&bus).closed.is_empty());
}

#[test]
fn a_second_call_waits_for_the_first() {
    let mut bus = backend();
    let first = choose(&mut bus, H1, &["org.gnome.Loupe"]);
    let second = choose(&mut bus, H2, &["org.gimp.GIMP"]);
    assert_eq!(told(&bus).requested.len(), 1);

    // The waiting one can't be answered yet.
    answer_with(&mut bus, H2, Some("org.gimp.GIMP"));
    assert!(answer(&bus.received(), second).is_none());

    answer_with(&mut bus, H1, Some("org.gnome.Loupe"));
    assert_eq!(response(&bus.received(), first).0, SUCCESS);
    let requested = &told(&bus).requested;
    assert_eq!(requested.len(), 2);
    assert_eq!(requested[1].handle, H2);
}

#[test]
fn closing_the_shown_one_ends_it_and_shows_the_next() {
    let mut bus = backend();
    let first = choose(&mut bus, H1, &["org.gnome.Loupe"]);
    choose(&mut bus, H2, &["org.gimp.GIMP"]);
    bus.received();

    let serial = close(&mut bus, H1);
    let received = bus.received();
    assert_eq!(
        answer(&received, serial).unwrap().kind(),
        MessageKind::MethodReturn
    );
    assert_eq!(response(&received, first), (ENDED, Options::new()));
    assert_eq!(told(&bus).closed, [H1]);
    assert_eq!(told(&bus).requested.last().unwrap().handle, H2);
}

#[test]
fn closing_a_waiting_one_ends_it_quietly() {
    let mut bus = backend();
    choose(&mut bus, H1, &["org.gnome.Loupe"]);
    let second = choose(&mut bus, H2, &["org.gimp.GIMP"]);
    bus.received();

    close(&mut bus, H2);
    assert_eq!(response(&bus.received(), second).0, ENDED);
    assert!(told(&bus).closed.is_empty());

    // The first finishing shows nothing more.
    answer_with(&mut bus, H1, None);
    assert_eq!(told(&bus).requested.len(), 1);
}

#[test]
fn updating_the_shown_choices_tells_the_sheet() {
    let mut bus = backend();
    choose(&mut bus, H1, &["org.gnome.Loupe"]);
    bus.received();

    let choices = vec!["org.gnome.Loupe".to_string(), "org.kde.gwenview".into()];
    let serial = update(&mut bus, H1, &choices);
    assert_eq!(
        answer(&bus.received(), serial).unwrap().kind(),
        MessageKind::MethodReturn
    );
    assert_eq!(told(&bus).updated, [(H1.to_string(), choices)]);
}

#[test]
fn updating_a_waiting_one_shows_its_new_choices_later() {
    let mut bus = backend();
    choose(&mut bus, H1, &["org.gnome.Loupe"]);
    choose(&mut bus, H2, &["org.gimp.GIMP"]);
    update(&mut bus, H2, &["org.kde.krita".to_string()]);
    assert!(told(&bus).updated.is_empty());

    answer_with(&mut bus, H1, None);
    assert_eq!(told(&bus).requested[1].choices, ["org.kde.krita"]);
}

#[test]
fn updating_an_unknown_request_is_not_found() {
    let mut bus = backend();
    let serial = update(&mut bus, H1, &["a".to_string()]);
    let received = bus.received();
    assert_eq!(error_name(answer(&received, serial).unwrap()), NOT_FOUND);
    assert!(told(&bus).updated.is_empty());
}

#[test]
fn a_reused_handle_is_refused() {
    let mut bus = backend();
    choose(&mut bus, H1, &["org.gnome.Loupe"]);
    let again = choose(&mut bus, H1, &["org.gimp.GIMP"]);
    let received = bus.received();
    assert_eq!(error_name(answer(&received, again).unwrap()), INVALID_ARGS);
    assert_eq!(told(&bus).requested.len(), 1);
}

#[test]
fn a_choice_with_a_token_answers_both() {
    let results = chosen("org.gnome.Loupe".into(), Some("tok-1".into()));
    assert_eq!(
        results,
        Options::from([
            ("choice".to_owned(), Value::Str("org.gnome.Loupe".into())),
            ("activation_token".to_owned(), Value::Str("tok-1".into())),
        ])
    );
}

#[test]
fn a_choice_without_a_token_answers_the_choice_alone() {
    for token in [None, Some(String::new())] {
        let results = chosen("org.gnome.Loupe".into(), token);
        assert_eq!(
            results,
            Options::from([("choice".to_owned(), Value::Str("org.gnome.Loupe".into()))])
        );
    }
}

/// `msg`, sent from `sender` and not xdg-desktop-portal: its answer.
fn from_stranger(bus: &mut FakeBus, msg: Message) -> Message {
    let serial = bus.send(msg.with_sender(":1.42"));
    bus.turn();
    let received = bus.received();
    answer(&received, serial).expect("an answer").clone()
}

#[test]
fn only_xdg_desktop_portal_may_call() {
    let mut bus = backend();
    let ask = call(PORTAL_PATH, IFACE, "ChooseApplication").with_body(&(
        ObjectPath::from(H1),
        "org.example.App",
        "wayland:abc",
        vec!["org.gnome.Loupe".to_string()],
        options(),
    ));
    assert_eq!(error_name(&from_stranger(&mut bus, ask)), ACCESS_DENIED);
    assert!(told(&bus).requested.is_empty());

    // A request xdg-desktop-portal made: no one else may update or close it.
    choose(&mut bus, H1, &["org.gnome.Loupe"]);
    let update = call(PORTAL_PATH, IFACE, "UpdateChoices")
        .with_body(&(ObjectPath::from(H1), vec!["org.gimp.GIMP".to_string()]));
    assert_eq!(error_name(&from_stranger(&mut bus, update)), ACCESS_DENIED);
    let close = call(H1, REQUEST_IFACE, "Close");
    assert_eq!(error_name(&from_stranger(&mut bus, close)), ACCESS_DENIED);
    assert!(told(&bus).updated.is_empty());
    assert!(told(&bus).closed.is_empty());
}

#[test]
fn anyone_may_read_the_version() {
    let mut bus = backend();
    let get =
        call(PORTAL_PATH, "org.freedesktop.DBus.Properties", "Get").with_body(&(IFACE, "version"));
    let answer = from_stranger(&mut bus, get);
    assert_eq!(answer.body::<(Value,)>().unwrap().0, Value::U32(2));
}
