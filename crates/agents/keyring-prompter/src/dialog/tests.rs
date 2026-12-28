use mecha_wayland::mechanix_widgets::NativeText;
use mecha_wayland::mechanix_widgets::prelude::{FontBook, Text};

use super::view::*;
use super::*;
use crate::signals::Answer;

const ID: u64 = 7;

/// What the dialog answered: (id, reply, the password if any, choice).
#[derive(Default)]
struct Sent(Vec<(u64, &'static str, Option<String>, bool)>);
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
    app.system(|app: &mut App, e: &PromptAnswered| {
        let (reply, password) = match &e.answer {
            Answer::Password(s) => ("yes", Some(String::from_utf8_lossy(s.as_bytes()).into())),
            Answer::Yes => ("yes", None),
            Answer::No => ("no", None),
        };
        app.resource_mut::<Sent>()
            .0
            .push((e.id, reply, password, e.choice_chosen));
    });
    app.tick();
    app
}

fn signal<S: Signal>(app: &mut App, s: S) {
    app.signal(s);
    app.flush();
    app.tick();
}

fn unlock() -> Properties {
    Properties {
        title: "Unlock Keyring".into(),
        message: "Authentication required".into(),
        description: "An application wants access to the keyring “login”, but it is locked".into(),
        continue_label: "Unlock".into(),
        cancel_label: "Cancel".into(),
        ..Properties::default()
    }
}

fn show(app: &mut App, kind: Kind, properties: Properties) {
    signal(
        app,
        PromptShown {
            id: ID,
            kind,
            properties,
        },
    );
}

fn asking(kind: Kind, properties: Properties) -> App {
    let mut app = app();
    show(&mut app, kind, properties);
    app
}

fn parts(app: &App) -> Parts {
    let view = app.resource::<Dialog>().view;
    app.widget::<KeyringDialog>(view).unwrap().parts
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

fn type_in(app: &mut App, field: usize, text: &str) {
    let input = parts(app).fields[field].input;
    emit_to(
        app,
        input,
        InputEdit {
            commit: Some(text.into()),
            ..Default::default()
        },
    );
}

fn submit_in(app: &mut App, field: usize) {
    let input = parts(app).fields[field].input;
    emit_to(app, input, InputSubmit);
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

fn input(app: &App, field: usize) -> &Input {
    app.widget::<Input>(parts(app).fields[field].input.id())
        .unwrap()
}

fn sent(app: &App) -> &[(u64, &'static str, Option<String>, bool)] {
    &app.resource::<Sent>().0
}

fn focused(app: &App) -> Option<NodeId> {
    app.resource::<KeyboardFocus>().focused()
}

#[test]
fn an_unlock_shows_the_message_and_description() {
    let app = asking(Kind::Password, unlock());
    let p = parts(&app);
    assert_eq!(text_of(&app, p.heading), "Authentication required");
    assert!(text_of(&app, p.description).contains("keyring “login”"));
    assert!(shown(&app, p.fields[0].root));
    assert!(!shown(&app, p.fields[1].root), "one field for an unlock");
    assert!(!shown(&app, p.choice));
    assert_eq!(note(&app), None);
    assert_eq!(
        focused(&app),
        Some(p.fields[0].input.id()),
        "typing goes to it"
    );
}

#[test]
fn the_title_heads_without_a_message() {
    let properties = Properties {
        title: "Unlock Keyring".into(),
        ..Properties::default()
    };
    let app = asking(Kind::Password, properties);
    assert_eq!(text_of(&app, parts(&app).heading), "Unlock Keyring");
}

#[test]
fn the_password_goes_and_the_sheet_waits() {
    let mut app = asking(Kind::Password, unlock());
    type_in(&mut app, 0, "hunter2");
    submit_in(&mut app, 0);
    assert_eq!(sent(&app), [(ID, "yes", Some("hunter2".into()), false)]);
    assert!(input(&app, 0).is_disabled(), "waiting for the client");
    assert_eq!(note(&app).as_deref(), Some(CHECKING));
    // A second Return sends nothing more.
    submit_in(&mut app, 0);
    assert_eq!(sent(&app).len(), 1);
}

#[test]
fn an_empty_password_isnt_sent() {
    let mut app = asking(Kind::Password, unlock());
    submit_in(&mut app, 0);
    let ok = parts(&app).ok;
    click(&mut app, ok);
    assert!(sent(&app).is_empty());
}

/// The password was wrong: the client prompts again with a warning; the
/// field is wiped and takes typing again.
#[test]
fn a_wrong_password_asks_again() {
    let mut app = asking(Kind::Password, unlock());
    type_in(&mut app, 0, "wrong");
    submit_in(&mut app, 0);
    let again = Properties {
        warning: "The unlock password was incorrect".into(),
        ..unlock()
    };
    show(&mut app, Kind::Password, again);
    assert!(!input(&app, 0).is_disabled());
    assert_eq!(input(&app, 0).text(), "");
    assert_eq!(
        note(&app).as_deref(),
        Some("The unlock password was incorrect")
    );
}

#[test]
fn cancel_says_no_and_the_sheet_goes() {
    let mut app = asking(Kind::Password, unlock());
    type_in(&mut app, 0, "half");
    let cancel = parts(&app).cancel;
    click(&mut app, cancel);
    assert_eq!(sent(&app), [(ID, "no", None, false)]);
    assert!(app.resource::<Dialog>().shown.is_none());
    assert_eq!(input(&app, 0).text(), "", "wiped");
    assert_eq!(focused(&app), None, "the keyboard is given up");
}

#[test]
fn closing_from_the_client_wipes_the_field() {
    let mut app = asking(Kind::Password, unlock());
    type_in(&mut app, 0, "secret");
    signal(&mut app, PromptClosed { id: ID });
    assert!(app.resource::<Dialog>().shown.is_none());
    assert_eq!(input(&app, 0).text(), "");
    assert!(sent(&app).is_empty(), "nothing is answered");
}

#[test]
fn another_prompts_close_is_ignored() {
    let mut app = asking(Kind::Password, unlock());
    signal(&mut app, PromptClosed { id: ID + 1 });
    assert!(app.resource::<Dialog>().shown.is_some());
}

fn new_keyring() -> Properties {
    Properties {
        title: "New Keyring Password".into(),
        message: "Choose password for new keyring".into(),
        password_new: true,
        ..Properties::default()
    }
}

#[test]
fn a_new_password_is_typed_twice() {
    let mut app = asking(Kind::Password, new_keyring());
    let p = parts(&app);
    assert!(shown(&app, p.fields[1].root));
    assert_eq!(text_of(&app, p.fields[0].placeholder), NEW_PASSWORD);
    assert_eq!(text_of(&app, p.fields[1].placeholder), CONFIRM_PASSWORD);
    type_in(&mut app, 0, "correct horse");
    // Return in the first moves on to the second.
    submit_in(&mut app, 0);
    assert!(sent(&app).is_empty());
    assert_eq!(focused(&app), Some(p.fields[1].input.id()));
    type_in(&mut app, 1, "correct horse");
    submit_in(&mut app, 1);
    assert_eq!(
        sent(&app),
        [(ID, "yes", Some("correct horse".into()), false)]
    );
}

#[test]
fn mismatched_passwords_stay_here() {
    let mut app = asking(Kind::Password, new_keyring());
    type_in(&mut app, 0, "one");
    type_in(&mut app, 1, "two");
    let ok = parts(&app).ok;
    click(&mut app, ok);
    assert!(sent(&app).is_empty());
    assert_eq!(note(&app).as_deref(), Some(MISMATCH));
    // Editing either clears it.
    type_in(&mut app, 1, "x");
    assert_eq!(note(&app), None);
}

/// A keyring may be made without a password, as gcr allows.
#[test]
fn a_new_password_may_be_blank() {
    let mut app = asking(Kind::Password, new_keyring());
    let ok = parts(&app).ok;
    click(&mut app, ok);
    assert_eq!(sent(&app), [(ID, "yes", Some(String::new()), false)]);
}

#[test]
fn a_confirm_asks_yes_or_no() {
    let properties = Properties {
        message: "Allow access?".into(),
        ..Properties::default()
    };
    let mut app = asking(Kind::Confirm, properties);
    let p = parts(&app);
    assert!(!shown(&app, p.fields[0].root));
    assert!(!shown(&app, p.fields[1].root));
    click(&mut app, p.ok);
    assert_eq!(sent(&app), [(ID, "yes", None, false)]);
}

#[test]
fn the_checkbox_starts_as_the_client_says_and_goes_back() {
    let properties = Properties {
        choice_label: "Save in password manager".into(),
        choice_chosen: true,
        ..unlock()
    };
    let mut app = asking(Kind::Password, properties);
    let p = parts(&app);
    assert!(shown(&app, p.choice));
    assert_eq!(text_of(&app, p.choice_label), "Save in password manager");
    assert!(shown(&app, p.tick));
    click(&mut app, p.choice);
    assert!(!shown(&app, p.tick));
    type_in(&mut app, 0, "pw");
    submit_in(&mut app, 0);
    assert_eq!(sent(&app), [(ID, "yes", Some("pw".into()), false)]);
}

#[test]
fn the_checkbox_follows_the_theme() {
    let properties = Properties {
        choice_label: "Save in password manager".into(),
        choice_chosen: true,
        ..unlock()
    };
    let mut app = asking(Kind::Password, properties);
    let p = parts(&app);
    app.set_theme(MechanixTheme::light());
    app.flush();
    app.tick();
    let light = MechanixTheme::light();
    let tick = app.widget::<Icon>(p.tick).unwrap().color();
    assert_eq!(tick, light.color(ColorRole::OnPrimary));
    let Some(Paint::Quad(quad)) = app.component::<Paint>(p.checkbox) else {
        panic!("the checkbox is a quad");
    };
    assert_eq!(quad.color, light.color(ColorRole::Primary));
    assert_eq!(quad.border_color, light.color(ColorRole::OnSurfaceVariant));
}

/// Another prompt shows: this one waits, hidden, and takes nothing until
/// its turn.
#[test]
fn it_waits_its_turn() {
    let mut app = app();
    assert!(::prompt::ask(&mut app, Owner::Polkit));
    show(&mut app, Kind::Password, unlock());
    assert!(!::prompt::has_turn(&app, Owner::Keyring));
    assert_eq!(focused(&app), None);
    ::prompt::close(&mut app, Owner::Polkit);
    app.flush();
    app.tick();
    assert!(::prompt::has_turn(&app, Owner::Keyring));
    assert_eq!(
        text_of(&app, parts(&app).heading),
        "Authentication required"
    );
    assert_eq!(focused(&app), Some(parts(&app).fields[0].input.id()));
}

#[test]
fn the_eye_shows_the_password() {
    let mut app = asking(Kind::Password, unlock());
    type_in(&mut app, 0, "pw");
    assert!(input(&app, 0).is_hidden());
    let reveal = parts(&app).fields[0].reveal;
    assert!(shown(&app, reveal));
    click(&mut app, reveal);
    assert!(!input(&app, 0).is_hidden());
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
fn a_confirmation_starts_on_no() {
    let mut app = asking(Kind::Confirm, unlock());
    press(&mut app, &[KeyMeaning::Right]);
    assert_eq!(nav_focus(&app), Some(parts(&app).cancel.id()));
    press(&mut app, &[KeyMeaning::Right, KeyMeaning::Enter]);
    assert_eq!(app.resource::<Sent>().0, [(ID, "yes", None, false)]);

    let mut app = asking(Kind::Confirm, unlock());
    press(&mut app, &[KeyMeaning::Escape]);
    assert_eq!(app.resource::<Sent>().0, [(ID, "no", None, false)]);
}

#[test]
fn keys_go_down_the_fields_to_the_checkbox() {
    let properties = Properties {
        password_new: true,
        choice_label: "Remember".into(),
        ..unlock()
    };
    let mut app = asking(Kind::Password, properties);
    let p = parts(&app);
    press(&mut app, &[KeyMeaning::Text("a".into()), KeyMeaning::Down]);
    assert_eq!(focused(&app), Some(p.fields[1].input.id()));
    press(&mut app, &[KeyMeaning::Text("a".into()), KeyMeaning::Down]);
    assert_eq!(nav_focus(&app), Some(p.choice.id()));
    press(&mut app, &[KeyMeaning::Enter, KeyMeaning::Up]);
    press(&mut app, &[KeyMeaning::Enter]);
    let sent = &app.resource::<Sent>().0;
    assert_eq!(*sent, [(ID, "yes", Some("a".into()), true)]);
}
