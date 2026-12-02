use dbus::fake::{FakeBus, UNIQUE};

use super::*;

const HANDLE: &str = "/org/freedesktop/portal/desktop/request/1_9/t1";

fn backend() -> FakeBus {
    let mut bus = FakeBus::new();
    assert!(install(&mut bus.app, BusId::Session));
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

fn choose(bus: &mut FakeBus) -> u32 {
    let choices = vec!["org.gnome.Loupe".to_string(), "org.gimp.GIMP".into()];
    let serial = bus.send(
        Message::method_call(PORTAL_PATH, "ChooseApplication")
            .with_interface(IFACE)
            .with_destination(UNIQUE)
            .with_sender(":1.9")
            .with_body(&(
                ObjectPath::from(HANDLE),
                "org.example.App",
                "wayland:abc",
                choices,
                options(),
            )),
    );
    bus.turn();
    serial
}

#[test]
fn a_call_is_decoded() {
    let chooser = Chooser::from_args((
        ObjectPath::from(HANDLE),
        "org.example.App".into(),
        "wayland:abc".into(),
        vec!["org.gnome.Loupe".into(), "org.gimp.GIMP".into()],
        options(),
    ));
    assert_eq!(
        chooser,
        Chooser {
            handle: HANDLE.into(),
            app_id: "org.example.App".into(),
            choices: vec!["org.gnome.Loupe".into(), "org.gimp.GIMP".into()],
            last_choice: Some("org.gnome.Loupe".into()),
            content_type: Some("image/png".into()),
            target: Some("file:///home/me/photo.png".into()),
        }
    );
}

#[test]
fn a_filename_is_preferred_and_empty_options_are_none() {
    let options = Options::from([
        ("filename".to_owned(), Value::Str("photo.png".into())),
        ("uri".to_owned(), Value::Str("file:///x".into())),
        ("last_choice".to_owned(), Value::Str(String::new())),
    ]);
    let chooser = Chooser::from_args((
        ObjectPath::from(HANDLE),
        String::new(),
        String::new(),
        Vec::new(),
        options,
    ));
    assert_eq!(chooser.target.as_deref(), Some("photo.png"));
    assert_eq!(chooser.last_choice, None);
    assert_eq!(chooser.content_type, None);
}

#[test]
fn a_call_is_answered_cancelled() {
    let mut bus = backend();
    let serial = choose(&mut bus);
    let received = bus.received();
    let reply = received
        .iter()
        .find(|m| m.reply_serial() == Some(serial))
        .expect("an answer");
    assert_eq!(reply.kind(), MessageKind::MethodReturn);
    assert_eq!(
        reply.body::<(u32, Options)>().unwrap(),
        (CANCELLED, Options::new())
    );
}
