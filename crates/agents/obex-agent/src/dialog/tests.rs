use mecha_wayland::mechanix_widgets::NativeText;
use mecha_wayland::mechanix_widgets::prelude::{FontBook, Text};

use ::prompt::PromptQueue;

use super::view::*;
use super::*;
use crate::signals::{DeviceInfo, FileInfo, Reply};

const TRANSFER: &str = "/org/bluez/obex/server/session0/transfer0";

/// The answers the dialog sent.
#[derive(Default)]
struct Sent(Vec<(u64, Reply)>);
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
    app.system(|app: &mut App, e: &PushAnswer| {
        app.resource_mut::<Sent>().0.push((e.id, e.reply));
    });
    app.tick();
    app
}

fn signal<S: Signal>(app: &mut App, s: S) {
    app.signal(s);
    app.flush();
    app.tick();
}

const PHONE: &str = "AA:BB:CC:DD:EE:FF";

/// The phone, by its address alone: as obexd's session gives it.
fn by_address() -> DeviceInfo {
    DeviceInfo {
        address: PHONE.into(),
        name: PHONE.into(),
        icon: None,
    }
}

fn push(app: &mut App, id: u64, name: &str, size: Option<u64>) {
    push_from(app, id, name, size, Some(by_address()));
}

fn push_from(app: &mut App, id: u64, name: &str, size: Option<u64>, device: Option<DeviceInfo>) {
    signal(
        app,
        PushRequested(Request {
            id,
            transfer: ObjectPath::from(TRANSFER),
            file: FileInfo {
                name: name.into(),
                size,
            },
            device,
        }),
    );
}

fn asking() -> App {
    let mut app = app();
    push(&mut app, 1, "photo.jpg", Some(2_100_000));
    app
}

fn parts(app: &App) -> Parts {
    let view = app.resource::<Dialog>().view;
    app.widget::<ReceiveDialog>(view).unwrap().parts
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

fn sent(app: &App) -> Vec<(u64, Reply)> {
    app.resource::<Sent>().0.clone()
}

fn is_open(app: &App) -> bool {
    app.resource::<Dialog>().shown.is_some()
}

#[test]
fn a_push_shows_the_file_and_its_size() {
    let app = asking();
    let p = parts(&app);
    assert!(is_open(&app));
    assert_eq!(text_of(&app, p.name), "photo.jpg");
    assert!(shown(&app, p.size));
    assert_eq!(text_of(&app, p.size), "2.1 MB");
}

#[test]
fn the_avatar_follows_the_theme() {
    let mut app = asking();
    let p = parts(&app);
    app.set_theme(MechanixTheme::light());
    app.flush();
    app.tick();
    let icon = app.widget::<Icon>(p.avatar).unwrap().color();
    assert_eq!(icon, MechanixTheme::light().color(ColorRole::Primary));
}

fn avatar(app: &App) -> SpriteId {
    let view = app.resource::<Dialog>().view;
    app.widget::<ReceiveDialog>(view).unwrap().avatar
}

#[test]
fn the_device_shows_by_its_address_until_named() {
    let app = asking();
    let p = parts(&app);
    assert_eq!(text_of(&app, p.device), PHONE);
    // The address is the name: shown once.
    assert!(!shown(&app, p.address));
    assert_eq!(avatar(&app), app.resource::<Icons>().bluetooth);
}

#[test]
fn a_named_device_shows_its_name_address_and_kind() {
    let mut app = asking();
    signal(
        &mut app,
        PushDevice {
            id: 1,
            device: DeviceInfo {
                address: PHONE.into(),
                name: "Pixel 9".into(),
                icon: Some("phone".into()),
            },
        },
    );
    let p = parts(&app);
    assert_eq!(text_of(&app, p.device), "Pixel 9");
    assert!(shown(&app, p.address));
    assert_eq!(text_of(&app, p.address), PHONE);
    assert_eq!(avatar(&app), app.resource::<Icons>().devices[DeviceKind::Phone as usize]);
    // The file stays below it.
    assert_eq!(text_of(&app, p.name), "photo.jpg");
}

#[test]
fn a_device_for_another_push_changes_nothing() {
    let mut app = asking();
    signal(
        &mut app,
        PushDevice {
            id: 2,
            device: DeviceInfo {
                address: PHONE.into(),
                name: "Pixel 9".into(),
                icon: None,
            },
        },
    );
    assert_eq!(text_of(&app, parts(&app).device), PHONE);
}

#[test]
fn an_unsaid_device_is_unknown() {
    let mut app = app();
    push_from(&mut app, 1, "photo.jpg", Some(1), None);
    let p = parts(&app);
    assert_eq!(text_of(&app, p.device), "Unknown device");
    assert!(!shown(&app, p.address));
}

#[test]
fn an_unknown_size_is_not_shown() {
    let mut app = app();
    push(&mut app, 1, "notes.txt", None);
    let p = parts(&app);
    assert_eq!(text_of(&app, p.name), "notes.txt");
    assert!(!shown(&app, p.size));
}

#[test]
fn ok_accepts() {
    let mut app = asking();
    let target = parts(&app).ok;
    click(&mut app, target);
    assert_eq!(sent(&app), vec![(1, Reply::Accept)]);
    assert!(!is_open(&app));
}

#[test]
fn cancel_declines() {
    let mut app = asking();
    let target = parts(&app).cancel;
    click(&mut app, target);
    assert_eq!(sent(&app), vec![(1, Reply::Reject)]);
    assert!(!is_open(&app));
}

#[test]
fn a_cancelled_push_closes_unanswered() {
    let mut app = asking();
    signal(&mut app, PushCancelled { id: 1 });
    assert!(!is_open(&app));
    assert!(sent(&app).is_empty());
    assert_eq!(app.resource::<PromptQueue>().shown(), None);
}

#[test]
fn a_cancel_for_another_push_changes_nothing() {
    let mut app = asking();
    signal(&mut app, PushCancelled { id: 2 });
    assert!(is_open(&app));
}

#[test]
fn nothing_shown_nothing_answered() {
    let mut app = app();
    let target = parts(&app).ok;
    click(&mut app, target);
    assert!(sent(&app).is_empty());
}

#[test]
fn a_push_waits_for_another_prompt_then_shows() {
    let mut app = app();
    ::prompt::ask(&mut app, Owner::Polkit);
    push(&mut app, 1, "photo.jpg", Some(1));
    assert!(!::prompt::has_turn(&app, Owner::Obex));
    assert!(app.resource::<PromptQueue>().is_waiting(Owner::Obex));

    ::prompt::close(&mut app, Owner::Polkit);
    app.flush();
    app.tick();
    assert!(::prompt::has_turn(&app, Owner::Obex));
    assert_eq!(text_of(&app, parts(&app).name), "photo.jpg");
    assert_eq!(app.resource::<PromptQueue>().shown(), Some(Owner::Obex));
}

#[test]
fn a_waiting_push_cancelled_leaves_the_line() {
    let mut app = app();
    ::prompt::ask(&mut app, Owner::Polkit);
    push(&mut app, 1, "photo.jpg", Some(1));
    signal(&mut app, PushCancelled { id: 1 });
    assert!(!app.resource::<PromptQueue>().is_waiting(Owner::Obex));
    assert_eq!(app.resource::<PromptQueue>().shown(), Some(Owner::Polkit));
}

#[test]
fn answering_hands_the_turn_on() {
    let mut app = asking();
    let target = parts(&app).ok;
    click(&mut app, target);
    assert_eq!(app.resource::<PromptQueue>().shown(), None);
    assert!(!::prompt::has_turn(&app, Owner::Obex));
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
fn by_key_a_push_starts_on_decline() {
    let mut app = asking();
    press(&mut app, &[KeyMeaning::Right]); // Only shows the focus.
    assert_eq!(nav_focus(&app), Some(parts(&app).cancel.id()));
    press(&mut app, &[KeyMeaning::Right, KeyMeaning::Enter]);
    assert_eq!(sent(&app), [(1, Reply::Accept)]);

    // Not on ✓, where the last was answered.
    push(&mut app, 2, "notes.txt", None);
    press(&mut app, &[]);
    assert_eq!(nav_focus(&app), Some(parts(&app).cancel.id()));
    press(&mut app, &[KeyMeaning::Enter]);
    assert_eq!(sent(&app)[1..], [(2, Reply::Reject)]);
}

#[test]
fn back_declines() {
    let mut app = asking();
    // The first only shows the focus. On ✓, Back still declines.
    press(&mut app, &[KeyMeaning::Right, KeyMeaning::Right]);
    assert_eq!(nav_focus(&app), Some(parts(&app).ok.id()));
    press(&mut app, &[KeyMeaning::Escape]);
    assert_eq!(sent(&app), [(1, Reply::Reject)]);
}

#[test]
fn a_device_named_late_leaves_the_focus() {
    let mut app = asking();
    press(&mut app, &[KeyMeaning::Right, KeyMeaning::Right]);
    let ok = parts(&app).ok.id();
    assert_eq!(nav_focus(&app), Some(ok));
    let device = DeviceInfo {
        name: "Pixel 9".into(),
        ..by_address()
    };
    signal(&mut app, PushDevice { id: 1, device });
    press(&mut app, &[]);
    assert_eq!(nav_focus(&app), Some(ok));
}
