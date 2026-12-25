use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

use mecha_wayland::mechanix_widgets::prelude::FontBook;

use prompt::PromptQueue;
use prompt::picker::{ClosePicker, OpenPicker, PickerIcon, PickerSelected, PickerSheet};

use super::*;

const H1: &str = "/org/freedesktop/portal/desktop/request/1_9/t1";
const H2: &str = "/org/freedesktop/portal/desktop/request/1_9/t2";

/// The one installed app in the fixture: `org.example.Viewer`, named
/// "Viewer", with an SVG icon.
const VIEWER: &str = "org.example.Viewer";
const DESKTOP: &str =
    "[Desktop Entry]\nType=Application\nName=Viewer\nExec=viewer %f\nIcon=viewer\n";
const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" fill="#f00"/></svg>"##;

/// A fresh data dir holding the fixture's app and its icon.
fn data_dir() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("portal-dialog-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    let apps = d.join("applications");
    let icons = mecha_wayland::icons::fixture_hicolor(&d);
    fs::create_dir_all(&apps).unwrap();
    fs::write(apps.join(format!("{VIEWER}.desktop")), DESKTOP).unwrap();
    fs::write(icons.join("viewer.svg"), SVG).unwrap();
    d
}

/// What the sheet answered.
#[derive(Default)]
struct Answers(Vec<(String, Option<String>)>);
impl Resource for Answers {}

/// The last picker opening: what the sheet was told to show.
#[derive(Default)]
struct LastOpen(Option<OpenPicker>);
impl Resource for LastOpen {}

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
    app.init_resource::<Answers>();
    app.init_resource::<LastOpen>();
    let dirs = vec![data_dir()];
    // The launcher's registry and icons, as it reads the same dirs, not
    // the host's theme.
    let installed = apps::scan(&dirs, &apps::EntryEnv::from_env());
    app.insert_resource(Registry::fixture(installed, Vec::new()));
    app.insert_resource(IconTheme::for_data_dirs(&dirs, None, "hicolor"));
    install(&mut app, dirs);
    app.system(|app: &mut App, e: &ChooserAnswered| {
        app.resource_mut::<Answers>()
            .0
            .push((e.handle.clone(), e.choice.clone()));
    });
    app.system(|app: &mut App, e: &Emitted<OpenPicker>| {
        let view = app.resource::<Dialog>().view;
        if e.targets.contains(&view.id()) {
            app.resource_mut::<LastOpen>().0 = Some(e.event.clone());
        }
    });
    app.tick();
    app
}

fn signal<S: Signal>(app: &mut App, s: S) {
    app.signal(s);
    app.flush();
    app.tick();
}

fn chooser(handle: &str, choices: &[&str]) -> Chooser {
    Chooser {
        handle: handle.into(),
        app_id: "org.example.App".into(),
        choices: choices.iter().map(|c| c.to_string()).collect(),
        last_choice: None,
        content_type: Some("image/png".into()),
        filename: None,
        uri: Some("file:///home/me/photo.png".into()),
    }
}

fn asking(choices: &[&str]) -> App {
    asking_for(chooser(H1, choices))
}

fn asking_for(chooser: Chooser) -> App {
    let mut app = app();
    signal(&mut app, ChooserRequested(chooser));
    app
}

fn picker(app: &App) -> Handle<PickerSheet> {
    app.resource::<Dialog>().view
}

fn generation(app: &App) -> u32 {
    app.resource::<Dialog>().generation
}

fn last_open(app: &App) -> Option<&OpenPicker> {
    app.resource::<LastOpen>().0.as_ref()
}

fn emit_to<E: Event>(app: &mut App, node: impl Into<NodeId>, e: E) {
    app.emit(e, node.into());
    app.flush();
    app.tick();
}

/// Tap row `index`, as the sheet's row click does.
fn pick(app: &mut App, index: usize) {
    emit_to(
        app,
        picker(app),
        PickerSelected {
            tag: generation(app),
            index,
        },
    );
}

/// ✕, as the sheet's dismiss does (the chooser takes no scrim tap).
fn dismiss(app: &mut App) {
    emit_to(app, picker(app), ClosePicker);
}

/// The rows' names, top to bottom; none once the chooser is gone.
fn rows(app: &App) -> Vec<String> {
    if shown(app).is_none() {
        return Vec::new();
    }
    last_open(app).map_or_else(Vec::new, |open| {
        open.items.iter().map(|item| item.label.clone()).collect()
    })
}

/// The subject's label under the title, if shown.
fn subject_label(app: &App) -> Option<String> {
    last_open(app).and_then(|open| open.subject.as_ref().map(|s| s.label.clone()))
}

fn shown(app: &App) -> Option<String> {
    app.resource::<Dialog>()
        .shown
        .as_ref()
        .map(|c| c.handle.clone())
}

fn answers(app: &App) -> &[(String, Option<String>)] {
    &app.resource::<Answers>().0
}

#[test]
fn nothing_shows_until_asked() {
    let app = app();
    assert_eq!(shown(&app), None);
    assert!(rows(&app).is_empty());
    assert!(last_open(&app).is_none());
}

#[test]
fn a_request_shows_one_row_per_choice() {
    let app = asking(&["org.gnome.Loupe", "org.gimp.GIMP"]);
    assert_eq!(shown(&app).as_deref(), Some(H1));
    assert_eq!(rows(&app), ["org.gnome.Loupe", "org.gimp.GIMP"]);
}

#[test]
fn tapping_a_row_answers_with_its_id_and_hides() {
    let mut app = asking(&["org.gnome.Loupe", "org.gimp.GIMP"]);
    pick(&mut app, 1);
    assert_eq!(answers(&app), [(H1.into(), Some("org.gimp.GIMP".into()))]);
    assert_eq!(shown(&app), None);
    assert!(rows(&app).is_empty());
}

#[test]
fn the_close_icon_cancels() {
    let mut app = asking(&["org.gnome.Loupe"]);
    dismiss(&mut app);
    assert_eq!(answers(&app), [(H1.into(), None)]);
    assert_eq!(shown(&app), None);
}

#[test]
fn updated_choices_redraw_the_rows() {
    let mut app = asking(&["org.gnome.Loupe"]);
    signal(
        &mut app,
        ChoicesUpdated {
            handle: H1.into(),
            choices: vec!["org.gnome.Loupe".into(), "org.kde.gwenview".into()],
        },
    );
    assert_eq!(rows(&app), ["org.gnome.Loupe", "org.kde.gwenview"]);
}

#[test]
fn another_choosers_update_changes_nothing() {
    let mut app = asking(&["org.gnome.Loupe"]);
    signal(
        &mut app,
        ChoicesUpdated {
            handle: H2.into(),
            choices: vec!["org.kde.gwenview".into()],
        },
    );
    assert_eq!(rows(&app), ["org.gnome.Loupe"]);
}

#[test]
fn closing_hides_without_answering() {
    let mut app = asking(&["org.gnome.Loupe"]);
    signal(&mut app, ChooserClosed { handle: H1.into() });
    assert_eq!(shown(&app), None);
    assert!(rows(&app).is_empty());
    assert!(answers(&app).is_empty());
}

#[test]
fn closing_another_chooser_keeps_this_one() {
    let mut app = asking(&["org.gnome.Loupe"]);
    signal(&mut app, ChooserClosed { handle: H2.into() });
    assert_eq!(shown(&app).as_deref(), Some(H1));
    assert_eq!(rows(&app), ["org.gnome.Loupe"]);
}

#[test]
fn the_next_chooser_replaces_the_rows() {
    let mut app = asking(&["org.gnome.Loupe"]);
    pick(&mut app, 0);
    signal(
        &mut app,
        ChooserRequested(chooser(H2, &["org.kde.gwenview"])),
    );
    assert_eq!(shown(&app).as_deref(), Some(H2));
    assert_eq!(rows(&app), ["org.kde.gwenview"]);
}

#[test]
fn an_installed_app_shows_by_its_name_and_icon() {
    let app = asking(&[VIEWER, "org.example.Gone"]);
    assert_eq!(rows(&app), ["Viewer", "org.example.Gone"]);
    let open = last_open(&app).expect("the chooser opened");
    assert!(matches!(open.items[0].icon, Some(PickerIcon::Image(_))));
    // No entry: its ID, and the generic app icon.
    assert!(matches!(open.items[1].icon, Some(PickerIcon::Glyph(_))));
}

#[test]
fn tapping_a_named_app_answers_with_its_id() {
    let mut app = asking(&[VIEWER]);
    pick(&mut app, 0);
    assert_eq!(answers(&app), [(H1.into(), Some(VIEWER.into()))]);
}

#[test]
fn the_last_used_app_comes_first_and_is_selected() {
    let app = asking_for(Chooser {
        last_choice: Some(VIEWER.into()),
        ..chooser(H1, &["org.example.Other", VIEWER])
    });
    assert_eq!(rows(&app), ["Viewer", "org.example.Other"]);
    let open = last_open(&app).expect("the chooser opened");
    assert!(open.items[0].selected);
    assert!(!open.items[1].selected);
}

#[test]
fn the_file_shows_under_the_title() {
    let app = asking(&[VIEWER]);
    assert_eq!(subject_label(&app).as_deref(), Some("photo.png"));
}

#[test]
fn nothing_shows_under_the_title_without_a_subject() {
    let app = asking_for(Chooser {
        uri: None,
        ..chooser(H1, &[VIEWER])
    });
    assert_eq!(subject_label(&app), None);
}

#[test]
fn no_choices_says_so() {
    let app = asking(&[]);
    assert!(rows(&app).is_empty());
    let open = last_open(&app).expect("the chooser opened");
    assert_eq!(
        open.empty.as_deref(),
        Some("No installed app can open this")
    );
}

#[test]
fn choices_hide_the_empty_message() {
    let mut app = asking(&[]);
    signal(
        &mut app,
        ChoicesUpdated {
            handle: H1.into(),
            choices: vec![VIEWER.into()],
        },
    );
    assert_eq!(rows(&app), ["Viewer"]);
}

fn queue(app: &App) -> &PromptQueue {
    app.resource::<PromptQueue>()
}

/// Another prompt takes the turn before anything is asked.
fn behind_polkit() -> App {
    let mut app = app();
    assert!(prompt::ask(&mut app, Owner::Polkit));
    app
}

fn release_polkit(app: &mut App) {
    prompt::close(app, Owner::Polkit);
    app.flush();
    app.tick();
}

#[test]
fn a_chooser_takes_the_turn() {
    let app = asking(&[VIEWER]);
    assert_eq!(queue(&app).shown(), Some(Owner::Portal));
}

#[test]
fn a_chooser_waits_while_another_prompt_shows() {
    let mut app = behind_polkit();
    signal(&mut app, ChooserRequested(chooser(H1, &[VIEWER])));
    assert!(queue(&app).is_waiting(Owner::Portal));
    assert!(rows(&app).is_empty());
    assert_eq!(subject_label(&app), None);

    release_polkit(&mut app);
    assert_eq!(queue(&app).shown(), Some(Owner::Portal));
    assert_eq!(rows(&app), ["Viewer"]);
    assert_eq!(subject_label(&app).as_deref(), Some("photo.png"));
}

#[test]
fn choices_updated_while_waiting_show_on_the_turn() {
    let mut app = behind_polkit();
    signal(&mut app, ChooserRequested(chooser(H1, &[VIEWER])));
    signal(
        &mut app,
        ChoicesUpdated {
            handle: H1.into(),
            choices: vec![VIEWER.into(), "org.example.Other".into()],
        },
    );
    assert!(rows(&app).is_empty());
    release_polkit(&mut app);
    assert_eq!(rows(&app), ["Viewer", "org.example.Other"]);
}

#[test]
fn a_chooser_closed_while_waiting_leaves_the_line() {
    let mut app = behind_polkit();
    signal(&mut app, ChooserRequested(chooser(H1, &[VIEWER])));
    signal(&mut app, ChooserClosed { handle: H1.into() });
    assert!(!queue(&app).is_waiting(Owner::Portal));
    release_polkit(&mut app);
    assert_eq!(queue(&app).shown(), None);
    assert_eq!(shown(&app), None);
    assert!(rows(&app).is_empty());
}

#[test]
fn answering_hands_the_turn_on() {
    let mut app = asking(&[VIEWER]);
    assert!(!prompt::ask(&mut app, Owner::Bluetooth));
    pick(&mut app, 0);
    assert_eq!(queue(&app).shown(), Some(Owner::Bluetooth));
}

#[test]
fn closing_hands_the_turn_on() {
    let mut app = asking(&[VIEWER]);
    assert!(!prompt::ask(&mut app, Owner::Bluetooth));
    signal(&mut app, ChooserClosed { handle: H1.into() });
    assert_eq!(queue(&app).shown(), Some(Owner::Bluetooth));
}

/// The launcher's registry, holding `VIEWER` as `name`.
fn registry_naming_viewer(name: &str) -> Registry {
    let viewer = DesktopApp {
        id: format!("{VIEWER}.desktop"),
        name: name.into(),
        exec: vec!["viewer".into()],
        icon: Some("viewer".into()),
        path: PathBuf::from(format!("/usr/share/applications/{VIEWER}.desktop")),
        ..Default::default()
    };
    Registry::fixture(vec![viewer], Vec::new())
}

#[test]
fn names_come_from_the_registry() {
    let mut app = app();
    app.insert_resource(registry_naming_viewer("Viewer, from the registry"));
    signal(&mut app, ChooserRequested(chooser(H1, &[VIEWER])));
    assert_eq!(rows(&app), ["Viewer, from the registry"]);
}

#[test]
fn a_choice_the_registry_doesnt_know_shows_by_its_id() {
    let mut app = app();
    signal(
        &mut app,
        ChooserRequested(chooser(H1, &[VIEWER, "org.example.New"])),
    );
    assert_eq!(rows(&app), ["Viewer", "org.example.New"]);
}

#[test]
fn an_app_the_lists_leave_out_still_shows_by_its_name() {
    let mut app = app();
    let mut viewer = app.resource::<Registry>().entries()[0].clone();
    viewer.no_display = true;
    app.insert_resource(Registry::fixture(vec![viewer], Vec::new()));
    signal(&mut app, ChooserRequested(chooser(H1, &[VIEWER])));
    assert_eq!(rows(&app), ["Viewer"]);
}
