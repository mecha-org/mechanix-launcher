use mecha_wayland::mechanix_widgets::NativeText;
use mecha_wayland::mechanix_widgets::prelude::{FontBook, Text};
use prompt::PromptQueue;

use super::password::{PSK_ERROR, WEP_KEY_ERROR, WRONG};
use super::view::*;
use super::*;
use crate::signals::{Reply, RequestKind};

/// What the dialog sent: the request's id, and the password (`None` for
/// a cancel).
#[derive(Default)]
struct Sent(Vec<(u64, Option<String>)>);
impl Resource for Sent {}

fn app() -> App {
    let mut app = App::new();
    app.add_module(RingModule::default())
        .add_module(TimerModule)
        .add_module(LayoutModule)
        .add_module(WindowModule)
        .add_module(PaintModule)
        .add_module(InteractivityModule)
        .add_module(AnimationModule)
        .add_module(ScrollModule)
        .add_module(NavigationModule)
        .add_module(MechanixTheme::dark())
        // The window's layer role; presentation's, which needs Wayland.
        .register_component::<Role>();
    let mut atlas = Atlas::new();
    let font = atlas.add_font(assets::fonts::GEIST_MONO).unwrap();
    app.insert_resource(atlas);
    app.insert_resource(FontBook::new(font));
    app.init_resource::<Sent>();
    install(&mut app);
    app.system(|app: &mut App, e: &SecretsAnswer| {
        let password = match &e.reply {
            Reply::Password(p) => Some(String::from_utf8(p.as_bytes().to_vec()).unwrap()),
            Reply::Cancel => None,
        };
        app.resource_mut::<Sent>().0.push((e.id, password));
    });
    app.tick();
    app
}

fn signal<S: Signal>(app: &mut App, s: S) {
    app.signal(s);
    app.flush();
    app.tick();
}

fn request(app: &mut App, id: u64, kind: RequestKind, retry: bool) {
    signal(
        app,
        SecretsRequested {
            id,
            request: Request {
                ssid: "Home".into(),
                kind,
                retry,
            },
        },
    );
}

fn asking(kind: RequestKind) -> App {
    let mut app = app();
    request(&mut app, 1, kind, false);
    app
}

fn parts(app: &App) -> Parts {
    let view = app.resource::<Dialog>().view;
    app.widget::<PasswordDialog>(view).unwrap().parts
}

fn emit_to<E: Event>(app: &mut App, node: impl Into<NodeId>, e: E) {
    app.emit(e, node.into());
    app.flush();
    app.tick();
}

fn click(app: &mut App, node: impl Into<NodeId>) {
    emit_to(
        app,
        node,
        Clicked {
            contact: Some(ContactId::Mouse),
            position: Point::default(),
        },
    );
}

fn type_in(app: &mut App, text: &str) {
    let input = parts(app).input;
    emit_to(
        app,
        input,
        InputEdit {
            commit: Some(text.into()),
            ..Default::default()
        },
    );
}

fn ok(app: &mut App) {
    let ok = parts(app).ok;
    click(app, ok);
}

fn text_of(app: &App, h: Handle<Text>) -> String {
    let native = app.widget::<Text>(h).unwrap().native();
    app.widget::<NativeText>(native)
        .unwrap()
        .props
        .string
        .clone()
}

fn shown(app: &App, node: impl Into<NodeId>) -> bool {
    app.component::<LayoutStyle>(node.into()).unwrap().display == Display::Flex
}

fn note(app: &App) -> Option<String> {
    let note = parts(app).note;
    shown(app, note).then(|| text_of(app, note))
}

fn ok_dimmed(app: &App) -> bool {
    app.widget::<Icon>(parts(app).ok_icon).unwrap().color().a < 1.0
}

fn field_text(app: &App) -> String {
    app.widget::<Input>(parts(app).input.id())
        .unwrap()
        .text()
        .to_owned()
}

fn sent(app: &App) -> &[(u64, Option<String>)] {
    &app.resource::<Sent>().0
}

fn is_open(app: &App) -> bool {
    app.resource::<Dialog>().shown.is_some()
}

fn queue(app: &App) -> &PromptQueue {
    app.resource::<PromptQueue>()
}

#[test]
fn shows_the_network() {
    let app = asking(RequestKind::Sae);
    assert!(is_open(&app));
    let p = parts(&app);
    assert_eq!(text_of(&app, p.ssid), "Home");
    assert_eq!(text_of(&app, p.security), "WPA3");
    assert_eq!(note(&app), None);
    assert!(ok_dimmed(&app));
}

#[test]
fn takes_the_keyboard() {
    let app = asking(RequestKind::Psk);
    let input = parts(&app).input.id();
    assert_eq!(app.resource::<KeyboardFocus>().focused(), Some(input));
}

#[test]
fn sends_the_password() {
    let mut app = asking(RequestKind::Psk);
    type_in(&mut app, "hunter2 hunter2");
    assert!(!ok_dimmed(&app));
    ok(&mut app);
    assert_eq!(sent(&app), [(1, Some("hunter2 hunter2".into()))]);
    assert!(!is_open(&app));
}

#[test]
fn return_sends_it_too() {
    let mut app = asking(RequestKind::Sae);
    type_in(&mut app, "x");
    let input = parts(&app).input;
    emit_to(&mut app, input, InputSubmit);
    assert_eq!(sent(&app), [(1, Some("x".into()))]);
}

#[test]
fn nothing_typed_sends_nothing() {
    let mut app = asking(RequestKind::Sae);
    ok(&mut app);
    assert!(sent(&app).is_empty());
    assert!(is_open(&app));
}

#[test]
fn a_password_too_short_is_not_sent() {
    let mut app = asking(RequestKind::Psk);
    type_in(&mut app, "short");
    ok(&mut app);
    assert!(sent(&app).is_empty());
    assert_eq!(note(&app).as_deref(), Some(PSK_ERROR));
    assert!(shown(&app, parts(&app).alert));
    // Kept, to fix.
    assert_eq!(field_text(&app), "short");

    // Typing clears the error.
    type_in(&mut app, "er!");
    assert_eq!(note(&app), None);
    ok(&mut app);
    assert_eq!(sent(&app), [(1, Some("shorter!".into()))]);
}

/// With `wep-key-type` unset, NetworkManager hashes a passphrase into
/// the key; with it set to a key, a passphrase is refused.
#[test]
fn a_wep_passphrase_is_sent_unless_a_key_is_asked_for() {
    let mut app = asking(RequestKind::Wep);
    type_in(&mut app, "my secret phrase");
    ok(&mut app);
    assert_eq!(sent(&app), [(1, Some("my secret phrase".into()))]);

    let mut app = asking(RequestKind::WepKey);
    type_in(&mut app, "my secret phrase");
    ok(&mut app);
    assert!(sent(&app).is_empty());
    assert_eq!(note(&app).as_deref(), Some(WEP_KEY_ERROR));
}

#[test]
fn a_retry_says_the_last_was_wrong() {
    let mut app = app();
    request(&mut app, 1, RequestKind::Psk, true);
    assert_eq!(note(&app).as_deref(), Some(WRONG));
    type_in(&mut app, "a");
    assert_eq!(note(&app), None);
}

#[test]
fn the_underline_follows_the_theme() {
    let mut app = asking(RequestKind::Psk);
    let p = parts(&app);
    app.set_theme(MechanixTheme::light());
    app.flush();
    app.tick();
    let light = MechanixTheme::light();
    let Some(Paint::Quad(line)) = app.component::<Paint>(p.line) else {
        panic!("the underline is a quad");
    };
    assert_eq!(line.color, light.color(ColorRole::Primary));
}

#[test]
fn masked_until_the_eye_shows_it() {
    let mut app = asking(RequestKind::Psk);
    let p = parts(&app);
    assert!(!shown(&app, p.reveal));
    type_in(&mut app, "secret");
    assert!(shown(&app, p.reveal));
    let revealed = |app: &App| {
        let view = app.resource::<Dialog>().view;
        app.widget::<PasswordDialog>(view).unwrap().revealed
    };
    assert!(!revealed(&app));
    click(&mut app, p.reveal);
    assert!(revealed(&app));
    click(&mut app, p.reveal);
    assert!(!revealed(&app));
}

#[test]
fn the_eye_hides_while_the_field_has_no_focus() {
    let mut app = asking(RequestKind::Psk);
    let p = parts(&app);
    type_in(&mut app, "secret");
    assert!(shown(&app, p.reveal));

    emit_to(&mut app, p.input, InputFocus { focused: false });
    assert!(!shown(&app, p.reveal));
    emit_to(&mut app, p.input, InputFocus { focused: true });
    assert!(shown(&app, p.reveal));
}

#[test]
fn cancel_sends_no_password() {
    let mut app = asking(RequestKind::Wep);
    type_in(&mut app, "abcde");
    let cancel = parts(&app).cancel;
    click(&mut app, cancel);
    assert_eq!(sent(&app), [(1, None)]);
    assert!(!is_open(&app));
}

#[test]
fn network_manager_cancelling_closes_it() {
    let mut app = asking(RequestKind::Psk);
    type_in(&mut app, "half typed");
    signal(&mut app, SecretsCancelled { id: 1 });
    assert!(!is_open(&app));
    assert!(sent(&app).is_empty());
    let input = parts(&app).input.id();
    assert_ne!(app.resource::<KeyboardFocus>().focused(), Some(input));
}

#[test]
fn a_cancel_for_another_request_is_ignored() {
    let mut app = asking(RequestKind::Psk);
    signal(&mut app, SecretsCancelled { id: 7 });
    assert!(is_open(&app));
}

/// What was typed for one request is gone for the next.
#[test]
fn the_next_request_starts_empty() {
    let mut app = asking(RequestKind::Psk);
    type_in(&mut app, "wrong password");
    ok(&mut app);
    request(&mut app, 2, RequestKind::Psk, true);
    assert_eq!(field_text(&app), "");
    assert_eq!(note(&app).as_deref(), Some(WRONG));
    let input = parts(&app).input.id();
    assert_eq!(app.resource::<KeyboardFocus>().focused(), Some(input));
}

// ---- Taking turns with the other prompts ----

fn has_turn(app: &App) -> bool {
    prompt::has_turn(app, Owner::Network)
}

#[test]
fn a_request_waits_hidden_while_another_prompt_shows() {
    let mut app = app();
    assert!(prompt::ask(&mut app, Owner::Polkit));
    request(&mut app, 1, RequestKind::Psk, false);
    assert!(is_open(&app));
    assert!(!has_turn(&app));
    assert!(queue(&app).is_waiting(Owner::Network));
    assert_eq!(text_of(&app, parts(&app).ssid), "");

    prompt::close(&mut app, Owner::Polkit);
    app.flush();
    app.tick();
    assert!(has_turn(&app));
    assert_eq!(queue(&app).shown(), Some(Owner::Network));
    assert_eq!(text_of(&app, parts(&app).ssid), "Home");
}

#[test]
fn a_request_cancelled_while_waiting_leaves_the_line() {
    let mut app = app();
    assert!(prompt::ask(&mut app, Owner::Bluetooth));
    request(&mut app, 1, RequestKind::Psk, false);
    signal(&mut app, SecretsCancelled { id: 1 });
    assert!(!is_open(&app));
    assert!(!queue(&app).is_waiting(Owner::Network));
}

#[test]
fn closing_gives_the_turn_back() {
    let mut app = asking(RequestKind::Psk);
    assert_eq!(queue(&app).shown(), Some(Owner::Network));
    let cancel = parts(&app).cancel;
    click(&mut app, cancel);
    assert_eq!(queue(&app).shown(), None);
    assert!(!has_turn(&app));
}

/// Give the dialog's window a size and the keyboard, and press `keys`.
fn press(app: &mut App, keys: &[KeyMeaning]) {
    let view = app.resource::<Dialog>().view.id();
    let window = app.component::<InWindow>(view).unwrap().0.unwrap();
    *app.component_mut::<LayoutStyle>(window).unwrap() =
        LayoutStyle::default().size(px(400.0), px(600.0));
    app.resource_mut::<KeyboardWindow>().0 = Some(window);
    app.tick();
    for meaning in keys {
        signal(
            app,
            KeyboardInput {
                meaning: meaning.clone(),
                state: KeyState::Pressed,
                modifiers: Modifiers::default(),
            },
        );
        // What it changed is laid out.
        app.tick();
    }
}

fn nav_focus(app: &App) -> Option<NodeId> {
    let window = app.resource::<KeyboardWindow>().0.unwrap();
    app.resource::<NavFocus>().focused(window)
}

#[test]
fn escape_leaves_the_field_then_cancels() {
    let mut app = asking(RequestKind::Psk);
    press(&mut app, &[KeyMeaning::Escape]);
    assert!(is_open(&app));
    assert_eq!(app.resource::<KeyboardFocus>().focused(), None);
    press(&mut app, &[KeyMeaning::Escape]);
    assert_eq!(sent(&app), [(1, None)]);
}

#[test]
fn keys_reach_the_eye_and_the_header() {
    let mut app = asking(RequestKind::Sae);
    let p = parts(&app);
    let revealed = |app: &App| {
        let view = app.resource::<Dialog>().view;
        app.widget::<PasswordDialog>(view).unwrap().revealed
    };
    press(&mut app, &[KeyMeaning::Text("x".into()), KeyMeaning::Tab]);
    assert_eq!(nav_focus(&app), Some(p.reveal.id()));
    press(&mut app, &[KeyMeaning::Enter]);
    assert!(revealed(&app));
    assert_eq!(nav_focus(&app), Some(p.reveal.id()), "it stays");
    press(&mut app, &[KeyMeaning::Left]);
    assert_eq!(nav_focus(&app), Some(p.input.id()));
    press(&mut app, &[KeyMeaning::Up]);
    assert_eq!(nav_focus(&app), Some(p.ok.id()), "✓, not ✕");
    press(&mut app, &[KeyMeaning::Enter]);
    assert_eq!(sent(&app), [(1, Some("x".into()))]);
}
