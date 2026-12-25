//! The drawer: a search bar over a scrolling list of every installed app.

use std::path::Path;

use mecha_wayland::icons::{IconCache, IconTheme, IconsChanged, RowIcon};
use mecha_wayland::prelude::*;
use screen::{AppLaunched, Hidden, Shown};

use crate::rank::{Hit, Ranker, Terms, fit};
use crate::row::{GAP, NAME_PX, RowBuilder, SIDE, Tapped};
use crate::search_bar::SearchBar;
use crate::{Activator, Launcher};
use apps::{
    DesktopApp, IconThemeModule, InstalledChanged, Launches, Registry, RegistryChanged, ShowLaunch,
};

/// Geist Mono advances 600 of its 1000 units per em for every glyph.
const ADVANCE_EM: f32 = 0.6;
const ICON: f32 = 48.0;
/// Space under the last row.
const LIST_BOTTOM: f32 = 24.0;

/// The most name chars a row of `width` fits beside its icon.
fn max_chars(width: f32) -> usize {
    let room = width - SIDE * 2.0 - ICON - GAP;
    (room / (NAME_PX * ADVANCE_EM)).floor().max(0.0) as usize
}

/// Emitted at the drawer when its width gives rows a new `max_chars`.
struct Refit(usize);
impl Event for Refit {}

/// Emitted at the drawer when the installed apps changed: the listed ones
/// now.
struct Reload(Vec<DesktopApp>);
impl Event for Reload {}

/// Emitted at the drawer when the icon theme changed.
struct Reicon;
impl Event for Reicon {}

pub(crate) struct DrawerBuilder {
    pub apps: Vec<DesktopApp>,
}

impl Build for DrawerBuilder {
    type Widget = Drawer;
}

pub(crate) struct Drawer {
    apps: Vec<DesktopApp>,
    icons: Vec<RowIcon>,
    /// What search matches each of `apps` on.
    terms: Vec<Terms>,
    ranker: Ranker,
    query: String,
    hits: Vec<Hit>,
    /// `None` until the first layout gives the drawer a width.
    max_chars: Option<usize>,
    focused: bool,
    bar: SearchBar,
    list: Handle<Scrollable>,
    rows: Vec<NodeId>,
}

impl Widget for Drawer {
    type Builder = DrawerBuilder;

    fn build(b: DrawerBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default().column().fill();
        *s.component_mut::<Paint>(me).unwrap() = Paint::Quad(Quad::new(Color::BLACK));
        // It covers the home page in the same window: the focus stays off
        // what is under it.
        *s.component_mut::<NavGroup>(me).unwrap() = NavGroup::column().modal();
        let bar = SearchBar::spawn(s, me);
        let list = s.spawn_with(
            me,
            scrollable().overscroll(Overscroll::YieldStart).style(
                LayoutStyle::default()
                    .block()
                    .fill()
                    .min_height(px(0.0))
                    .padding(Insets::new(px(0.0), px(0.0), px(LIST_BOTTOM), px(0.0))),
            ),
            (NavGroup::column(),),
        );
        // A tap on the list takes the focus from the search, and with it
        // the keyboard. The search bar, its clear button included, leaves
        // it there.
        *s.component_mut::<Focusable>(list).unwrap() = Focusable(true);

        // After the input's own handlers, so its text is already updated.
        let input = bar.input;
        s.on::<InputEdit>(input, |ctx, _| sync_query(ctx))
            .on::<KeyPress>(input, |ctx, _| sync_query(ctx))
            .on::<KeyRepeat>(input, |ctx, _| sync_query(ctx))
            .on::<InputFocus>(input, |ctx, e| on_focus(ctx, e.focused))
            .on::<InputSubmit>(input, |ctx, _| launch_top(ctx))
            .on::<Clicked>(bar.clear, |ctx, _| clear(ctx))
            .on::<Tapped>(me, |ctx, e| launch(ctx, e.0))
            .on::<Refit>(me, |ctx, e| {
                ctx.me().max_chars = Some(e.0);
                rebuild_rows(ctx);
            })
            .on::<Hidden>(me, |ctx, _| on_hidden(ctx))
            .on::<Reload>(me, |ctx, e| reload(ctx, e.0.clone()))
            .on::<Reicon>(me, |ctx, _| reicon(ctx))
            .on::<Shown>(me, |ctx, _| on_shown(ctx));

        let apps = b.apps;
        let icons = {
            let (mut atlas, mut cache, mut theme) =
                s.fetch::<(ResMut<Atlas>, ResMut<IconCache>, ResMut<IconTheme>)>(me);
            resolve_icons(&mut atlas, &mut cache, &mut theme, &apps)
        };
        let mut ranker = Ranker::new();
        let terms = terms(&apps);
        let hits = ranker.rank(&terms, "");
        let mut drawer = Drawer {
            apps,
            icons,
            terms,
            ranker,
            query: String::new(),
            hits,
            max_chars: None,
            focused: false,
            bar,
            list,
            rows: Vec::new(),
        };
        drawer.rows = row_builders(&drawer, me.id())
            .into_iter()
            .map(|row| s.spawn(list, row).id())
            .collect();
        drawer
    }
}

/// The running apps' front windows by desktop id, and how to activate one.
/// Kept current from the [`Registry`], which may be absent (no compositor
/// support, or tests): then nothing is running and taps launch.
struct Running {
    fronts: Vec<(String, ToplevelId)>,
    activator: Activator,
    launcher: Launcher,
}
impl Resource for Running {}

/// Sent by a tap on a running app; the activator runs with the app.
struct Activate(ToplevelId);
impl Signal for Activate {}

/// Sent by a tap on an app that isn't running or starting; the launcher
/// runs with the app, under its launch placeholder.
struct StartApp {
    app: DesktopApp,
}
impl Signal for StartApp {}

/// Production activator: raise the window for the seat, if the compositor
/// offers toplevel management.
pub(crate) fn activate_toplevel(app: &mut App, id: ToplevelId) {
    if !(app.has_resource::<Toplevels>()
        && app.has_resource::<Wayland>()
        && app.has_resource::<WlSeat>())
    {
        return;
    }
    let (toplevels, mut wl, seat) = app.query::<(Res<Toplevels>, ResMut<Wayland>, Res<WlSeat>)>();
    toplevels.activate(&mut wl, *seat, id);
}

fn sync_running(app: &mut App) {
    if !app.has_resource::<Registry>() {
        return;
    }
    let fronts = {
        let registry = app.resource::<Registry>();
        registry
            .apps()
            .iter()
            .filter_map(|a| {
                let entry = registry.entries().get(a.entry?)?;
                Some((entry.id.clone(), a.front))
            })
            .collect()
    };
    app.resource_mut::<Running>().fronts = fronts;
}

/// Registers the drawer's systems. Call once.
pub(crate) fn install(app: &mut App, activator: Activator, launcher: Launcher) {
    // First, so the theme rereads an install before the rows look it up.
    app.add_module(IconThemeModule::from_env());
    app.insert_resource(Running {
        fronts: Vec::new(),
        activator,
        launcher,
    });
    sync_running(app);
    apps::starting::install(app);
    apps::placeholder::install(app);
    app.system(|app: &mut App, _: &RegistryChanged| sync_running(app))
        .system(|app: &mut App, _: &Emitted<Shown>| sync_running(app))
        .system(|app: &mut App, _: &InstalledChanged| {
            let apps = listed(app);
            to_drawers(app, Reload(apps));
        })
        .system(|app: &mut App, _: &IconsChanged| to_drawers(app, Reicon))
        .system(|app: &mut App, e: &Activate| {
            let activator = app.resource::<Running>().activator.clone();
            activator(app, e.0);
        })
        .system(|app: &mut App, e: &StartApp| {
            let launch = apps::placeholder::start(app, &e.app);
            let launcher = app.resource::<Running>().launcher.clone();
            launcher(app, &e.app, launch);
        });
    app.system(refit_on_layout);
}

/// The registry's listed entries, A-Z; none without a registry.
pub(crate) fn listed(app: &App) -> Vec<DesktopApp> {
    if !app.has_resource::<Registry>() {
        return Vec::new();
    }
    app.resource::<Registry>().listed().cloned().collect()
}

/// What search matches each app on: its name, then its command's name,
/// `Keywords` and `GenericName`.
fn terms(apps: &[DesktopApp]) -> Vec<Terms> {
    apps.iter()
        .map(|a| {
            let command = a
                .exec
                .first()
                .and_then(|c| Path::new(c).file_name())
                .and_then(|n| n.to_str());
            Terms::new(
                &a.name,
                [
                    command.into_iter().collect(),
                    a.keywords.iter().map(String::as_str).collect(),
                    a.generic_name.as_deref().into_iter().collect(),
                ],
            )
        })
        .collect()
}

fn resolve_icons(
    atlas: &mut Atlas,
    cache: &mut IconCache,
    theme: &mut IconTheme,
    apps: &[DesktopApp],
) -> Vec<RowIcon> {
    apps.iter()
        .map(|a| cache.icon(atlas, theme, a.icon.as_deref(), ICON))
        .collect()
}

fn row_builders(d: &Drawer, drawer: NodeId) -> Vec<RowBuilder> {
    d.hits
        .iter()
        .map(|hit| {
            let name = &d.apps[hit.index].name;
            let (name, positions) = fit(name, &hit.positions, d.max_chars.unwrap_or(usize::MAX));
            RowBuilder {
                name,
                positions,
                icon: d.icons[hit.index],
                index: hit.index,
                drawer,
            }
        })
        .collect()
}

fn rebuild_rows(ctx: &mut Context<'_, Drawer>) {
    for row in std::mem::take(&mut ctx.me().rows) {
        ctx.remove(row);
    }
    let me = ctx.handle().id();
    let list = ctx.me().list;
    let rows = row_builders(ctx.me(), me)
        .into_iter()
        .map(|row| ctx.spawn(list, row).id())
        .collect();
    ctx.me().rows = rows;
}

fn rerank(ctx: &mut Context<'_, Drawer>) {
    let d = ctx.me();
    d.hits = d.ranker.rank(&d.terms, &d.query);
    rebuild_rows(ctx);
}

/// Reads the field; on a change, re-ranks. Restyles the bar either way.
fn sync_query(ctx: &mut Context<'_, Drawer>) {
    let input = ctx.me().bar.input;
    let text = ctx
        .widget::<Input>(input)
        .map(|i| i.text().to_string())
        .unwrap_or_default();
    if text != ctx.me().query {
        ctx.me().query = text;
        rerank(ctx);
    }
    restyle_bar(ctx);
}

fn restyle_bar(ctx: &mut Context<'_, Drawer>) {
    let d = ctx.me();
    let (bar, has_text) = (d.bar, !d.query.is_empty());
    let active = d.focused || has_text;
    bar.show(ctx, active, has_text);
}

fn on_focus(ctx: &mut Context<'_, Drawer>, focused: bool) {
    ctx.me().focused = focused;
    restyle_bar(ctx);
}

/// Empties the field and shows every app again.
fn clear_query(ctx: &mut Context<'_, Drawer>) {
    let input = ctx.me().bar.input;
    if let Some(mut c) = ctx.at(input) {
        c.set_text("");
    }
    sync_query(ctx);
}

fn clear(ctx: &mut Context<'_, Drawer>) {
    clear_query(ctx);
    if ctx.me().focused {
        // Tells the input method the text is now empty.
        let input = ctx.me().bar.input;
        ctx.emit(InputFocus { focused: true }, input);
    }
}

fn launch(ctx: &mut Context<'_, Drawer>, index: usize) {
    let d = ctx.me();
    let Some(app) = d.apps.get(index) else {
        return;
    };
    let entry = app.clone();
    let front = ctx
        .resource::<Running>()
        .fronts
        .iter()
        .find(|(running, _)| *running == entry.id)
        .map(|&(_, front)| front);
    // Already starting: its placeholder again, not a second start.
    let starting = ctx
        .resource::<Launches>()
        .iter()
        .find(|l| l.app.id == entry.id)
        .map(|l| l.id);
    match (front, starting) {
        (Some(front), _) => ctx.signal(Activate(front)),
        (None, Some(launch)) => ctx.signal(ShowLaunch(launch)),
        // Starting is asynchronous: a failure ends its launch later.
        (None, None) => ctx.signal(StartApp { app: entry }),
    }
    clear_query(ctx);
    ctx.signal(AppLaunched);
}

/// Enter in the search opens the best match. With nothing typed there is
/// none, only the first app of all.
fn launch_top(ctx: &mut Context<'_, Drawer>) {
    let d = ctx.me();
    if d.query.trim().is_empty() {
        return;
    }
    if let Some(index) = d.hits.first().map(|hit| hit.index) {
        launch(ctx, index);
    }
}

/// Ready to type into the search, however the drawer was opened: what the
/// on-screen keyboard shows for that is its own to say.
fn on_shown(ctx: &mut Context<'_, Drawer>) {
    let input = ctx.me().bar.input;
    ctx.resource_mut::<KeyboardFocus>().focus(input.id());
    ctx.emit(InputFocus { focused: true }, input);
}

/// Blurs and clears the search; safe to repeat.
fn on_hidden(ctx: &mut Context<'_, Drawer>) {
    if ctx.me().focused {
        let input = ctx.me().bar.input;
        ctx.emit(InputFocus { focused: false }, input);
    }
    clear_query(ctx);
}

/// Emit `event` at every drawer.
fn to_drawers<E: Event>(app: &mut App, event: E) {
    let drawers: Vec<NodeId> = app.widgets::<Drawer>().map(|(id, _)| id).collect();
    app.emit(event, drawers);
}

/// Shows `apps`, the listed apps after an install or removal.
fn reload(ctx: &mut Context<'_, Drawer>, apps: Vec<DesktopApp>) {
    if apps == ctx.me().apps {
        return;
    }
    let d = ctx.me();
    d.terms = terms(&apps);
    d.apps = apps;
    look_up_icons(ctx);
    rerank(ctx);
}

/// Looks the icons up again, in the theme as it is now, and shows them.
fn reicon(ctx: &mut Context<'_, Drawer>) {
    look_up_icons(ctx);
    rebuild_rows(ctx);
}

fn look_up_icons(ctx: &mut Context<'_, Drawer>) {
    let apps = std::mem::take(&mut ctx.me().apps);
    let icons = {
        let (mut atlas, mut cache, mut theme) =
            ctx.fetch::<(ResMut<Atlas>, ResMut<IconCache>, ResMut<IconTheme>)>();
        resolve_icons(&mut atlas, &mut cache, &mut theme, &apps)
    };
    let d = ctx.me();
    d.apps = apps;
    d.icons = icons;
}

fn refit_on_layout(app: &mut App, _: &LayoutDone) {
    let drawers: Vec<(NodeId, Option<usize>)> = app
        .widgets::<Drawer>()
        .map(|(id, d)| (id, d.max_chars))
        .collect();
    for (id, current) in drawers {
        let width = app
            .component::<ComputedLayout>(id)
            .map_or(0.0, |l| l.rect.width());
        if width <= 0.0 {
            continue;
        }
        let fits = max_chars(width);
        if current != Some(fits) {
            app.emit(Refit(fits), id);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    use mecha_wayland::mechanix_widgets::{self as mw, ColorSource, prelude::FontBook};
    use screen::{LaunchPlaceholderDown, LaunchPlaceholderUp, Screen};

    use super::*;
    use crate::AppDrawer;
    use crate::row::Row;
    use apps::{
        AppKey, EntryEnv, LaunchId, LaunchPlaceholder, Launches, RunningApp, ShowLaunch, StopLaunch,
    };

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" fill="#0a0"/></svg>"##;

    fn data_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("app-drawer-ui-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn install(data: &Path, id: &str, name: &str, exec: &str) {
        let apps = data.join("applications");
        fs::create_dir_all(&apps).unwrap();
        fs::write(
            apps.join(format!("{id}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\nIcon={id}\n"),
        )
        .unwrap();
        let icons = mecha_wayland::icons::fixture_hicolor(data);
        fs::write(icons.join(format!("{id}.svg")), SVG).unwrap();
    }

    fn three(name: &str) -> PathBuf {
        let d = data_dir(name);
        install(&d, "camera", "Camera", "camera");
        install(
            &d,
            "chromium",
            "Chromium",
            "chromium-browser --incognito %U",
        );
        install(&d, "clock", "Clock", "clock");
        d
    }

    /// A drawer screen, and the data dir its registry reads.
    struct Setup {
        screen: AppDrawer,
        data: PathBuf,
    }

    impl Setup {
        fn launcher(self, f: impl Fn(&mut App, &DesktopApp, LaunchId) + 'static) -> Setup {
            Setup {
                screen: self.screen.launcher(f),
                ..self
            }
        }

        fn activator(self, f: impl Fn(&mut App, ToplevelId) + 'static) -> Setup {
            Setup {
                screen: self.screen.activator(f),
                ..self
            }
        }
    }

    fn drawer(data: &Path) -> Setup {
        Setup {
            screen: AppDrawer::new(),
            data: data.to_path_buf(),
        }
    }

    /// The apps installed in `data`, as the registry would read them.
    fn entries(data: &Path) -> Vec<DesktopApp> {
        apps::scan(&[data.to_path_buf()], &EntryEnv::from_env())
    }

    struct Ui {
        app: App,
        win: NodeId,
        drawer: NodeId,
    }

    #[derive(Default)]
    struct Launched(usize);
    impl Resource for Launched {}

    fn count_launch(app: &mut App, _: &AppLaunched) {
        app.resource_mut::<Launched>().0 += 1;
    }

    /// text-input's focus rule, which needs a compositor to install: a
    /// focused field the keyboard focus moved off blurs.
    fn blur_on_focus_moved(app: &mut App, _: &OnChanged<KeyboardFocus>) {
        let focus = app.resource::<KeyboardFocus>().focused();
        let fields: Vec<NodeId> = app
            .widgets::<Drawer>()
            .filter(|(_, d)| d.focused)
            .map(|(_, d)| d.bar.input.id())
            .filter(|&field| focus != Some(field))
            .collect();
        for field in fields {
            app.emit(InputFocus { focused: false }, field);
        }
    }

    /// The drawer of `setup`, nothing running.
    fn ui(setup: Setup) -> Ui {
        ui_running(setup, &[])
    }

    /// The drawer of `setup`, with `running` apps (app id, window).
    fn ui_running(setup: Setup, running: &[(&str, u32)]) -> Ui {
        let registry = registry_with(&setup.data, running);
        let screen = setup.screen;
        let mut app = App::new();
        app.insert_resource(registry);
        // Icons from the fixture's data dir alone, not the host's theme.
        let theme = IconTheme::for_data_dirs(std::slice::from_ref(&setup.data), None, "hicolor");
        app.insert_resource(theme);
        app.add_module(LayoutModule)
            .add_module(PaintModule)
            .add_module(WindowModule)
            .add_module(InteractivityModule)
            .add_module(AnimationModule)
            .add_module(ScrollModule)
            .add_module(NavigationModule)
            .add_module(MechanixTheme::dark())
            .init_resource::<Launched>()
            .system(count_launch)
            .system(blur_on_focus_moved);
        // PresentationModule registers Role, for the launch placeholder's
        // window; it needs a live compositor.
        app.register_component::<Role>();
        app.insert_resource(Atlas::new());
        let (regular, light) = {
            let mut atlas = app.resource_mut::<Atlas>();
            (
                atlas.add_font(assets::fonts::GEIST_MONO).unwrap(),
                atlas.add_font(assets::fonts::GEIST_MONO_LIGHT).unwrap(),
            )
        };
        app.insert_resource(FontBook::new(regular).light(light));
        let root = app.root();
        let win = app
            .spawn(
                root,
                window().layout(LayoutStyle::default().column().size(px(390.0), px(844.0))),
            )
            .id();
        let drawer = screen.build(&mut app, win);
        app.tick();
        app.tick();
        Ui { app, win, drawer }
    }

    impl Ui {
        fn me(&self) -> &Drawer {
            self.app.widget::<Drawer>(self.drawer).unwrap()
        }

        fn input(&self) -> NodeId {
            self.me().bar.input.id()
        }

        fn list(&self) -> NodeId {
            self.me().list.id()
        }

        fn rows(&self) -> Vec<NodeId> {
            let list = self.list();
            self.app
                .children(list)
                .unwrap()
                .iter()
                .copied()
                .filter(|&c| self.app.widget::<Row>(c).is_some())
                .collect()
        }

        fn names(&self) -> Vec<String> {
            self.rows()
                .into_iter()
                .map(|r| self.app.widget::<Row>(r).unwrap().name().to_string())
                .collect()
        }

        fn text(&self) -> String {
            self.app
                .widget::<Input>(self.input())
                .unwrap()
                .text()
                .to_string()
        }

        fn type_in(&mut self, s: &str) {
            let input = self.input();
            self.app.emit(InputFocus { focused: true }, input);
            self.app.emit(
                InputEdit {
                    commit: Some(s.into()),
                    ..Default::default()
                },
                input,
            );
            self.app.tick();
        }

        fn click(&mut self, node: NodeId) {
            self.app.emit(
                Clicked {
                    contact: Some(ContactId::Touch(0)),
                    position: Point::ZERO,
                },
                node,
            );
            self.app.tick();
        }
    }

    #[test]
    fn lists_every_app_a_to_z() {
        let ui = ui(drawer(&three("all")));
        assert_eq!(ui.names(), ["Camera", "Chromium", "Clock"]);
    }

    #[test]
    fn typing_filters_and_highlights() {
        let mut ui = ui(drawer(&three("filter")));
        ui.type_in("chr");
        assert_eq!(ui.names(), ["Chromium"]);

        let row = ui.rows()[0];
        let r = ui.app.widget::<Row>(row).unwrap();
        assert_eq!(r.runs()[0], ("Chr".to_string(), true));
        assert_eq!(r.runs()[1], ("omium".to_string(), false));
        let first = ui
            .app
            .descendants(row)
            .find_map(|n| ui.app.widget::<mw::Text>(n))
            .unwrap();
        assert_eq!(first.color, Some(ColorSource::Role(ColorRole::Primary)));
        assert_eq!(first.weight, Some(FontWeight::Regular));
    }

    #[test]
    fn no_match_shows_no_rows() {
        let mut ui = ui(drawer(&three("none")));
        ui.type_in("zzz");
        assert!(ui.rows().is_empty());
        let bar = ui.app.children(ui.drawer).unwrap()[0];
        assert!(ui.app.descendants(bar).any(|n| n == ui.input()));
    }

    #[test]
    fn clear_button_lies_inside_the_field() {
        let mut ui = ui(drawer(&three("inside")));
        ui.type_in("c");
        let clear = ui.me().bar.clear.id();
        let rect = |n| ui.app.component::<ComputedLayout>(n).unwrap().rect;
        let (field, button) = (rect(ui.input()), rect(clear));
        assert!(button.width() >= 44.0 && button.height() > 0.0);
        assert!(field.contains(button.origin));
        assert!(button.right() <= field.right() && button.bottom() <= field.bottom());
    }

    #[test]
    fn clear_restores_the_list() {
        let mut ui = ui(drawer(&three("clear")));
        ui.type_in("chr");
        assert_eq!(ui.rows().len(), 1);
        assert!(ui.me().focused);

        // A real tap at the button's centre, through hit testing.
        let clear = ui.me().bar.clear.id();
        let r = ui.app.component::<ComputedLayout>(clear).unwrap().rect;
        let at = Point::new(r.x() + r.width() / 2.0, r.y() + r.height() / 2.0);
        for phase in [
            ContactPhase::Moved,
            ContactPhase::Pressed,
            ContactPhase::Released,
        ] {
            let window = ui.win;
            ui.app.signal(ContactInput {
                window,
                contact: ContactId::Touch(0),
                phase,
                position: at,
                time: 0,
            });
            ui.app.flush();
        }
        ui.app.tick();

        assert_eq!(ui.names(), ["Camera", "Chromium", "Clock"]);
        assert_eq!(ui.text(), "");
        assert!(ui.me().focused);
    }

    #[test]
    fn tap_launches_clears_and_signals() {
        let seen: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
        let rec = seen.clone();
        let screen = drawer(&three("tap")).launcher(move |_, entry, _| {
            assert_eq!(entry.id, "chromium.desktop");
            rec.borrow_mut().push(entry.exec.clone());
        });
        let mut ui = ui(screen);
        ui.type_in("chr");
        let row = ui.rows()[0];
        ui.click(row);

        assert_eq!(*seen.borrow(), [["chromium-browser", "--incognito"]]);
        assert_eq!(ui.text(), "");
        assert_eq!(ui.rows().len(), 3);
        assert_eq!(ui.app.resource::<Launched>().0, 1);
    }

    /// A registry of the apps installed in `data`, with `running` ones
    /// (app id, window).
    fn registry_with(data: &Path, running: &[(&str, u32)]) -> Registry {
        let entries = entries(data);
        let apps = running
            .iter()
            .map(|&(app_id, n)| RunningApp {
                key: AppKey::Entry(app_id.into()),
                entry: entries
                    .iter()
                    .position(|e| e.id == format!("{app_id}.desktop")),
                windows: vec![ToplevelId::from_raw(n)],
                dialogs: Vec::new(),
                modal: false,
                pids: Vec::new(),
                front: ToplevelId::from_raw(n),
                last_used: 1,
                title: String::new(),
            })
            .collect();
        Registry::fixture(entries, apps)
    }

    #[test]
    fn tap_on_running_app_activates_instead() {
        let launched: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
        let activated: Rc<RefCell<Vec<ToplevelId>>> = Rc::default();
        let (l, a) = (launched.clone(), activated.clone());
        let screen = drawer(&three("run"))
            .launcher(move |_, entry, _| l.borrow_mut().push(entry.exec.clone()))
            .activator(move |_, id| a.borrow_mut().push(id));
        let mut ui = ui_running(screen, &[("chromium", 7)]);
        ui.type_in("chr");
        let row = ui.rows()[0];
        ui.click(row);

        assert_eq!(*activated.borrow(), [ToplevelId::from_raw(7)]);
        assert!(launched.borrow().is_empty());
        assert_eq!(ui.text(), "");
        assert_eq!(ui.app.resource::<Launched>().0, 1);
    }

    #[test]
    fn tap_on_stopped_app_still_launches() {
        let launched: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
        let activated: Rc<RefCell<Vec<ToplevelId>>> = Rc::default();
        let (l, a) = (launched.clone(), activated.clone());
        let screen = drawer(&three("stopped"))
            .launcher(move |_, entry, _| l.borrow_mut().push(entry.exec.clone()))
            .activator(move |_, id| a.borrow_mut().push(id));
        let mut ui = ui(screen);
        ui.type_in("chr");
        let row = ui.rows()[0];
        ui.click(row);

        assert_eq!(launched.borrow().len(), 1);
        assert!(activated.borrow().is_empty());
        assert_eq!(ui.app.resource::<Launched>().0, 1);
    }

    /// Search for `query` and tap the first row.
    fn tap_first(ui: &mut Ui, query: &str) {
        ui.type_in(query);
        let row = ui.rows()[0];
        ui.click(row);
        ui.app.tick();
    }

    #[test]
    fn activating_a_running_app_shows_no_placeholder() {
        let screen = drawer(&three("no-placeholder")).activator(|_, _| {});
        let mut ui = ui_running(screen, &[("chromium", 7)]);
        tap_first(&mut ui, "chr");
        assert!(launches(&ui).is_empty());
    }

    fn launches(ui: &Ui) -> Vec<LaunchId> {
        ui.app.resource::<Launches>().iter().map(|l| l.id).collect()
    }

    /// The container asks the placeholder signals made: `(up, down)`.
    #[derive(Default)]
    struct Asked(u32, u32);
    impl Resource for Asked {}

    /// The placeholder follows its container: a tap asks for it, nav hiding
    /// it (the user went elsewhere) leaves the launch going, and the launch
    /// ending gives up only a container still asked for.
    #[test]
    fn the_placeholder_follows_its_container() {
        let screen = drawer(&three("placeholder-container")).launcher(|_, _, _| {});
        let mut ui = ui(screen);
        let root = ui.app.root();
        let placeholder = LaunchPlaceholder.build(&mut ui.app, root);
        ui.app
            .init_resource::<Asked>()
            .system(|app: &mut App, _: &LaunchPlaceholderUp| app.resource_mut::<Asked>().0 += 1)
            .system(|app: &mut App, _: &LaunchPlaceholderDown| app.resource_mut::<Asked>().1 += 1);
        let asked = |ui: &Ui| {
            let a = ui.app.resource::<Asked>();
            (a.0, a.1)
        };

        tap_first(&mut ui, "chr");
        assert_eq!(asked(&ui), (1, 0));
        assert_eq!(launches(&ui).len(), 1);
        let launch = launches(&ui)[0];

        ui.app.emit(Hidden, vec![placeholder]);
        ui.app.tick();
        assert_eq!(launches(&ui), [launch], "the launch goes on");

        ui.app.signal(ShowLaunch(launch));
        ui.app.tick();
        assert_eq!(asked(&ui), (2, 0));
        ui.app.signal(StopLaunch(launch));
        ui.app.tick();
        assert_eq!(asked(&ui), (2, 1));
        assert!(launches(&ui).is_empty());

        // Over with its container already closed: nothing to give up.
        tap_first(&mut ui, "chr");
        let launch = launches(&ui)[0];
        ui.app.emit(Hidden, vec![placeholder]);
        ui.app.tick();
        ui.app.signal(StopLaunch(launch));
        ui.app.tick();
        assert_eq!(asked(&ui), (3, 1));
    }

    /// A second tap while the app starts brings its placeholder back; it
    /// doesn't start the app again.
    #[test]
    fn tapping_an_app_still_starting_shows_its_placeholder_again() {
        let started = Rc::new(RefCell::new(0));
        let s = started.clone();
        let screen =
            drawer(&three("placeholder-again")).launcher(move |_, _, _| *s.borrow_mut() += 1);
        let mut ui = ui(screen);
        #[derive(Default)]
        struct Shown(u32);
        impl Resource for Shown {}
        ui.app
            .init_resource::<Shown>()
            .system(|app: &mut App, _: &ShowLaunch| app.resource_mut::<Shown>().0 += 1);
        tap_first(&mut ui, "chr");
        assert_eq!(*started.borrow(), 1);
        assert_eq!(launches(&ui).len(), 1);

        tap_first(&mut ui, "chr");
        assert_eq!(*started.borrow(), 1, "started once");
        assert_eq!(launches(&ui).len(), 1);
        assert_eq!(ui.app.resource::<Shown>().0, 1, "its placeholder again");
    }

    #[test]
    fn a_press_on_the_list_blurs_the_search() {
        let mut ui = ui(drawer(&three("press-list")));
        ui.type_in("c");
        assert!(ui.me().focused);

        // A real press on a row, through hit testing: the start of a
        // scroll or a tap alike.
        let row = ui.rows()[0];
        let r = ui.app.component::<ComputedLayout>(row).unwrap().rect;
        let at = Point::new(r.x() + r.width() / 2.0, r.y() + r.height() / 2.0);
        for phase in [ContactPhase::Moved, ContactPhase::Pressed] {
            let window = ui.win;
            ui.app.signal(ContactInput {
                window,
                contact: ContactId::Touch(0),
                phase,
                position: at,
                time: 0,
            });
            ui.app.flush();
        }
        ui.app.tick();
        assert!(!ui.me().focused);
    }

    #[test]
    fn hidden_blurs_and_clears_the_search() {
        let mut ui = ui(drawer(&three("focus")));
        assert!(!ui.me().focused);
        ui.type_in("chr");
        assert!(ui.me().focused);

        let d = ui.drawer;
        ui.app.emit(Hidden, d);
        ui.app.tick();
        assert!(!ui.me().focused);
        assert_eq!(ui.text(), "");
        assert_eq!(ui.rows().len(), 3);
    }

    impl Ui {
        fn show(&mut self) {
            self.app.resource_mut::<KeyboardWindow>().0 = Some(self.win);
            let d = self.drawer;
            self.app.emit(Shown, d);
            self.app.tick();
        }

        fn key(&mut self, meaning: KeyMeaning) {
            self.app.signal(KeyboardInput {
                meaning,
                state: KeyState::Pressed,
                modifiers: Modifiers::default(),
            });
            self.app.flush();
            self.app.tick();
        }

        fn focused(&self) -> Option<NodeId> {
            self.app.resource::<NavFocus>().focused(self.win)
        }
    }

    /// A launcher that notes the ids of what it starts.
    fn noting(name: &str) -> (Setup, Rc<RefCell<Vec<String>>>) {
        let started: Rc<RefCell<Vec<String>>> = Rc::default();
        let s = started.clone();
        let screen =
            drawer(&three(name)).launcher(move |_, app, _| s.borrow_mut().push(app.id.clone()));
        (screen, started)
    }

    #[test]
    fn opened_it_takes_typing_and_enter_opens_the_best_match() {
        let (screen, started) = noting("key-type");
        let mut ui = ui(screen);
        ui.show();
        assert!(ui.me().focused);
        ui.key(KeyMeaning::Enter);
        assert!(started.borrow().is_empty(), "nothing typed, nothing opened");

        ui.key(KeyMeaning::Text("cl".into()));
        assert_eq!(ui.names()[0], "Clock");
        ui.key(KeyMeaning::Enter);
        assert_eq!(*started.borrow(), ["clock.desktop"]);
        assert_eq!(ui.text(), "");
    }

    #[test]
    fn the_searchs_text_is_clear_of_its_focus_ring() {
        let mut ui = ui(drawer(&three("key-ring")));
        ui.show();
        ui.key(KeyMeaning::Down);
        ui.key(KeyMeaning::Up);
        assert!(ui.app.resource::<NavFocus>().is_visible());
        let x = |n| ui.app.component::<ComputedLayout>(n).unwrap().rect.x();
        let slot = ui.app.parent(ui.input()).unwrap();
        // The placeholder and the field's own text start together.
        let texts: Vec<f32> = [
            ui.app
                .descendants(slot)
                .find(|&n| ui.app.widget::<mw::Text>(n).is_some()),
            ui.app
                .descendants(ui.input())
                .find(|&n| ui.app.widget::<Text>(n).is_some()),
        ]
        .into_iter()
        .map(|n| x(n.unwrap()))
        .collect();
        assert_eq!(texts[0], texts[1]);
        let ring = ui.app.resource::<FocusRing>().width;
        assert!(texts[0] - x(ui.input()) >= ring * 2.0);
    }

    #[test]
    fn enter_with_no_match_opens_nothing() {
        let (screen, started) = noting("key-none");
        let mut ui = ui(screen);
        ui.show();
        ui.key(KeyMeaning::Text("zzz".into()));
        ui.key(KeyMeaning::Enter);
        assert!(started.borrow().is_empty());
        assert_eq!(ui.text(), "zzz");
    }

    #[test]
    fn the_arrows_go_between_the_search_and_the_list() {
        let (screen, started) = noting("key-list");
        let mut ui = ui(screen);
        ui.show();
        ui.key(KeyMeaning::Down);
        assert_eq!(ui.focused(), Some(ui.rows()[0]));
        assert!(!ui.me().focused, "typing left the search");
        ui.key(KeyMeaning::Up);
        assert_eq!(ui.focused(), Some(ui.input()));
        assert!(ui.me().focused, "and is back");

        ui.key(KeyMeaning::Down);
        ui.key(KeyMeaning::Down);
        ui.key(KeyMeaning::Enter);
        assert_eq!(*started.borrow(), ["chromium.desktop"]);
    }

    #[test]
    fn down_goes_to_the_best_match_after_typing() {
        let mut ui = ui(drawer(&three("key-match")));
        ui.show();
        // The list remembers a row the typing then removes.
        ui.key(KeyMeaning::Down);
        ui.key(KeyMeaning::Down);
        ui.key(KeyMeaning::Tab);
        assert_eq!(ui.focused(), Some(ui.input()));
        ui.key(KeyMeaning::Text("c".into()));
        ui.key(KeyMeaning::Down);
        assert_eq!(ui.focused(), Some(ui.rows()[0]));
    }

    #[test]
    fn the_list_scrolls_with_the_focus() {
        let data = data_dir("key-scroll");
        for i in 0..40 {
            install(&data, &format!("app{i:02}"), &format!("App {i:02}"), "a");
        }
        let mut ui = ui(drawer(&data));
        ui.show();
        for _ in 0..40 {
            ui.key(KeyMeaning::Down);
        }
        let last = *ui.rows().last().unwrap();
        assert_eq!(ui.focused(), Some(last));
        let rect = |n| ui.app.component::<ComputedLayout>(n).unwrap().rect;
        let list = ui.list();
        let scroll = ui.app.component::<Viewport>(list).unwrap().scroll.y;
        assert!(scroll > 0.0);
        assert!(rect(last).bottom() - scroll <= rect(list).bottom());
    }

    #[test]
    fn shrinking_list_clamps_scroll() {
        let data = data_dir("clamp");
        for i in 0..58 {
            install(
                &data,
                &format!("filler{i:02}"),
                &format!("Filler {i:02}"),
                "f",
            );
        }
        install(&data, "zebra1", "Zebra One", "z");
        install(&data, "zebra2", "Zebra Two", "z");
        let mut ui = ui(drawer(&data));
        assert_eq!(ui.rows().len(), 60);

        let list = ui.list();
        let l = *ui.app.component::<ComputedLayout>(list).unwrap();
        let last = *ui.rows().last().unwrap();
        let bottom = ui
            .app
            .component::<ComputedLayout>(last)
            .unwrap()
            .rect
            .bottom();
        let max = bottom + l.padding.bottom - l.rect.y() - l.rect.height();
        assert!(max > 0.0, "60 rows overflow the list");
        ui.app.component_mut::<Viewport>(list).unwrap().scroll.y = max;

        ui.type_in("zebra");
        assert_eq!(ui.rows().len(), 2);
        assert_eq!(ui.app.component::<Viewport>(list).unwrap().scroll.y, 0.0);
    }

    #[test]
    fn installs_and_removals_reach_the_list() {
        let data = three("installed");
        let mut ui = ui(drawer(&data));
        install(&data, "files", "Files", "nautilus");
        install(&data, "quiet", "Quiet", "quiet");
        fs::write(
            data.join("applications/quiet.desktop"),
            "[Desktop Entry]\nType=Application\nName=Quiet\nExec=quiet\nNoDisplay=true\n",
        )
        .unwrap();
        fs::remove_file(data.join("applications/clock.desktop")).unwrap();
        // As the registry does after its rescan.
        ui.app.insert_resource(registry_with(&data, &[]));
        ui.app.signal(InstalledChanged);
        ui.app.tick();
        assert_eq!(ui.names(), ["Camera", "Chromium", "Files"]);
    }
}
