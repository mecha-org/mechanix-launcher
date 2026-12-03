use mecha_wayland::mechanix_widgets::NativeText;
use mecha_wayland::mechanix_widgets::prelude::{FontBook, Text};

use super::view::*;
use super::*;

const H1: &str = "/org/freedesktop/portal/desktop/request/1_9/t1";
const H2: &str = "/org/freedesktop/portal/desktop/request/1_9/t2";

/// What the sheet answered.
#[derive(Default)]
struct Answers(Vec<(String, Option<String>)>);
impl Resource for Answers {}

fn app() -> App {
    let mut app = App::new();
    app.add_module(RingModule::default())
        .add_module(TimerModule)
        .add_module(LayoutModule)
        .add_module(WindowModule)
        .add_module(PaintModule)
        .add_module(InteractivityModule)
        .add_module(MechanixTheme::dark())
        // The window's layer role; presentation's, which needs Wayland.
        .register_component::<Role>();
    let mut atlas = Atlas::new();
    let font = atlas.add_font(assets::fonts::GEIST_MONO).unwrap();
    app.insert_resource(atlas);
    app.insert_resource(FontBook::new(font));
    app.init_resource::<Answers>();
    install(&mut app);
    app.system(|app: &mut App, e: &ChooserAnswered| {
        app.resource_mut::<Answers>()
            .0
            .push((e.handle.clone(), e.choice.clone()));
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
        target: Some("file:///home/me/photo.png".into()),
    }
}

fn asking(choices: &[&str]) -> App {
    let mut app = app();
    signal(&mut app, ChooserRequested(chooser(H1, choices)));
    app
}

fn sheet(app: &App) -> &ChooserSheet {
    let view = app.resource::<Dialog>().view;
    app.widget::<ChooserSheet>(view).unwrap()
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
            contact: ContactId::Mouse,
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

/// The rows' labels, top to bottom.
fn rows(app: &App) -> Vec<String> {
    sheet(app)
        .rows
        .iter()
        .map(|&r| text_of(app, app.widget::<ChoiceRow>(r).unwrap().label))
        .collect()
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
    let gimp = sheet(&app).rows[1];
    click(&mut app, gimp);
    assert_eq!(answers(&app), [(H1.into(), Some("org.gimp.GIMP".into()))]);
    assert_eq!(shown(&app), None);
    assert!(rows(&app).is_empty());
}

#[test]
fn the_close_icon_cancels() {
    let mut app = asking(&["org.gnome.Loupe"]);
    let cancel = sheet(&app).parts.cancel;
    click(&mut app, cancel);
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
    let row = sheet(&app).rows[0];
    click(&mut app, row);
    signal(
        &mut app,
        ChooserRequested(chooser(H2, &["org.kde.gwenview"])),
    );
    assert_eq!(shown(&app).as_deref(), Some(H2));
    assert_eq!(rows(&app), ["org.kde.gwenview"]);
}
