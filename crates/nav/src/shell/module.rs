//! `NavModule`: spawns the nav windows in order, builds every screen into
//! its container node, and applies the stack's first state.

use std::collections::HashMap;
use std::rc::Rc;

use mecha_wayland::prelude::*;
use screen::{AppLaunched, LaunchPlaceholderDown, LaunchPlaceholderUp};

use super::apply::{Action, ContainerNodes, Nav, NavWindow, apply, on_resized};
use super::input::{on_claimed, on_contact};
use super::tick::on_frame;
use crate::core::{AreaId, ContainerSpec, ExternalEvent, Input, NavConfig, Stack, Trigger};

/// One nav window: its touch area, layer role, layout and containers.
pub struct WindowSpec {
    area: AreaId,
    role: Role,
    layout: LayoutStyle,
    containers: Vec<ContainerSpec>,
    no_input: bool,
    takes_keyboard: bool,
    home: bool,
    clear: Color,
}

pub fn nav_window(area: AreaId, role: Role, layout: LayoutStyle) -> WindowSpec {
    WindowSpec {
        area,
        role,
        layout,
        containers: Vec::new(),
        no_input: false,
        takes_keyboard: false,
        home: false,
        clear: Color::BLACK,
    }
}

impl WindowSpec {
    /// Adds a root container. Later containers draw over earlier ones.
    pub fn container(mut self, c: ContainerSpec) -> Self {
        self.containers.push(c);
        self
    }

    /// Takes no input at all: touches fall through to what is beneath.
    /// Applied on the window's first `Resized`.
    pub fn no_input(mut self) -> Self {
        self.no_input = true;
        self
    }

    /// Takes the keyboard focus while any of its containers is shown: its
    /// layer surface asks for it exclusively, which a hidden one cannot
    /// have. A layer window covering the apps takes it from them, so their
    /// text inputs disable and an input method hides its keyboard; hidden
    /// again, it gives it back, they enable again and it shows.
    ///
    /// [`open_with_keyboard`](super::open_with_keyboard) decides it each time
    /// a window is opened instead.
    pub fn takes_keyboard(mut self) -> Self {
        self.takes_keyboard = true;
        self
    }

    /// Is home: a layer window below the apps (on the bottom layer), which
    /// shows over them while any of its containers is shown, the compositor
    /// hiding them ([`Surfaces::set_showing_home`]). When an app comes to
    /// the front by itself, the stack hears [`ExternalEvent::HomeLeft`].
    pub fn home(mut self) -> Self {
        self.home = true;
        self
    }

    /// Clears to transparent instead of black: where nothing is drawn,
    /// what is beneath shows. Input is unchanged.
    pub fn transparent(mut self) -> Self {
        self.clear = Color::TRANSPARENT;
        self
    }
}

/// The gesture navigation. Windows are spawned in the order they are
/// added, which is their stacking order within a layer.
///
/// Expects the host to have installed layout, paint and window (and
/// whatever the screens need, such as a `FontBook`), and for presentation,
/// Wayland with `ZwlrLayerShellV1` bound.
pub struct NavModule {
    cfg: NavConfig,
    windows: Vec<WindowSpec>,
    actions: Vec<(Box<dyn Trigger>, Action)>,
}

impl NavModule {
    pub fn new(cfg: NavConfig) -> Self {
        Self {
            cfg,
            windows: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// Runs `f` when a gesture commits `trigger`, moving no container: for
    /// things that own their window, such as the on-screen keyboard. It
    /// runs after the stack's state is applied.
    pub fn action(mut self, trigger: impl Trigger, f: impl Fn(&mut App) + 'static) -> Self {
        self.actions.push((Box::new(trigger), Rc::new(f)));
        self
    }

    pub fn window(mut self, w: WindowSpec) -> Self {
        self.windows.push(w);
        self
    }
}

/// Absolute, inset 0, the parent's full size.
fn full_size() -> LayoutStyle {
    LayoutStyle::default()
        .absolute()
        .inset(Insets::all(px(0.0)))
        .fill()
}

impl Module for NavModule {
    fn install(self, app: &mut App) {
        let mut roots = Vec::new();
        // Each root container's window index.
        let mut root_window = HashMap::new();
        let mut windows = Vec::new();
        let root = app.root();
        for (i, w) in self.windows.into_iter().enumerate() {
            for c in w.containers {
                root_window.insert(c.id, i);
                roots.push(c);
            }
            let mut role = w.role;
            if w.takes_keyboard
                && let Role::Layer(l) = &mut role
            {
                l.keyboard_interactivity = KeyboardInteractivity::Exclusive;
            }
            let (is_layer, keyboard) = match &role {
                Role::Layer(l) => (true, l.keyboard_interactivity),
                _ => (false, KeyboardInteractivity::None),
            };
            let node = app
                .spawn_with(
                    root,
                    window().title(w.area.0).layout(w.layout).clear(w.clear),
                    (role,),
                )
                .id();
            windows.push(NavWindow {
                node,
                is_layer,
                area: w.area,
                containers: Vec::new(),
                no_input: w.no_input,
                home: w.home,
                keyboard,
                keyboard_lent: false,
            });
        }

        let (mut stack, rows) = Stack::new(self.cfg, roots);
        let actions = self
            .actions
            .into_iter()
            .map(|(trigger, f)| {
                stack.action(trigger);
                f
            })
            .collect();
        // In z order, so a parent's node exists before its children's.
        let mut built = Vec::new();
        for (id, parent, screen) in rows {
            let (window, parent_node) = match parent {
                None => {
                    let i = root_window[&id];
                    (i, windows[i].node)
                }
                Some(p) => {
                    let &(_, i, node, _) = built
                        .iter()
                        .find(|(c, _, _, _)| *c == p)
                        .expect("a parent is built before its children");
                    (i, node)
                }
            };
            let node = app.spawn(parent_node, div().style(full_size())).id();
            let screen = screen.build(app, node);
            windows[window].containers.push(id);
            built.push((id, window, node, screen));
        }
        // After every child container, so each cover is its node's last child.
        let containers = built
            .into_iter()
            .map(|(id, window, node, screen)| ContainerNodes {
                id,
                window,
                node,
                screen,
                // Only a fade: taps go through to the screen.
                cover: app
                    .spawn_with(node, div().style(full_size()), (PassInput(true),))
                    .id(),
            })
            .collect();

        app.insert_resource(Nav {
            stack,
            windows,
            containers,
            sizes: HashMap::new(),
            pressed: Vec::new(),
            last_tick: None,
            actions,
        });
        app.system(on_resized);
        app.system(on_contact);
        app.system(on_claimed);
        app.system(on_frame);
        app.insert_resource(SeenToplevels::default());
        app.system(|app: &mut App, _: &AppLaunched| feed(app, ExternalEvent::AppLaunched));
        app.system(|app: &mut App, _: &LaunchPlaceholderUp| {
            feed(app, ExternalEvent::LaunchPlaceholderUp)
        });
        app.system(|app: &mut App, _: &LaunchPlaceholderDown| {
            feed(app, ExternalEvent::LaunchPlaceholderDown)
        });
        app.system(|app: &mut App, e: &NavExternal| feed(app, e.0));
        app.system(on_showing_home);
        app.system(on_toplevels_changed);
        apply(app);
    }
}

/// Signalled by the host for an [`ExternalEvent`] only it can see, such as
/// [`ExternalEvent::Locked`]: the stack opens and closes what opens and
/// closes on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavExternal(pub ExternalEvent);
impl Signal for NavExternal {}

/// Feeds `e`, a screen's (such as its app launch), the compositor's or the
/// host's, to the stack, which opens and closes what opens and closes on
/// it, and shows the result.
fn feed(app: &mut App, e: ExternalEvent) {
    handle(app, e);
    apply(app);
}

/// Feeds `e` to the stack, for a caller that applies once after several.
fn handle(app: &mut App, e: ExternalEvent) {
    app.resource_mut::<Nav>().stack.handle(Input::External(e));
}

/// Feeds the compositor's leaving home by itself, at a home window, to the
/// stack: an app came to the front, and what shows home closes.
fn on_showing_home(app: &mut App, e: &Emitted<ShowingHome>) {
    if e.event.showing {
        return;
    }
    let at_home = {
        let nav = app.resource::<Nav>();
        nav.windows
            .iter()
            .any(|w| w.home && e.targets.contains(&w.node))
    };
    if at_home {
        feed(app, ExternalEvent::HomeLeft);
    }
}

#[derive(Default)]
struct SeenToplevels {
    /// The open windows that have had focus.
    focused: Vec<ToplevelId>,
    /// Whether any app window, not a dialog, was open.
    any_app: bool,
    /// Whether the focused window is fullscreen.
    fullscreen: bool,
    /// Whether a fullscreen app is what shows: the stack last heard
    /// `FullscreenEntered`.
    fullscreen_shown: bool,
}
impl Resource for SeenToplevels {}

/// Feeds the app windows' comings and goings to the stack:
///
/// - An app window's first focus, so an app opened from elsewhere shows
///   rather than staying behind the shell. Dialogs and focus returning to
///   a window, as when another closes, do not count.
/// - The last app window closing, so the shell shows rather than nothing,
///   whether the app was closed or exited by itself.
/// - The focused window going fullscreen or back (see
///   [`feed_fullscreen`]).
fn on_toplevels_changed(app: &mut App, _: &ToplevelsChanged) {
    if !app.has_resource::<Toplevels>() {
        return;
    }
    let (opened, last_closed, fullscreen_changed) = {
        let (toplevels, mut seen) = app.query::<(Res<Toplevels>, ResMut<SeenToplevels>)>();
        let opened = toplevels
            .iter()
            .any(|t| t.activated && t.parent.is_none() && !seen.focused.contains(&t.id));
        seen.focused = toplevels
            .iter()
            .filter(|t| t.last_activated != 0)
            .map(|t| t.id)
            .collect();
        let any_app = toplevels.iter().any(|t| t.parent.is_none());
        let last_closed = std::mem::replace(&mut seen.any_app, any_app) && !any_app;
        let fullscreen = toplevels.iter().any(|t| t.activated && t.fullscreen);
        let fullscreen_changed = std::mem::replace(&mut seen.fullscreen, fullscreen) != fullscreen;
        (opened, last_closed, fullscreen_changed)
    };
    for (happened, event) in [
        (opened, ExternalEvent::WindowOpened),
        (last_closed, ExternalEvent::LastWindowClosed),
    ] {
        if happened {
            handle(app, event);
        }
    }
    if opened || last_closed || fullscreen_changed {
        apply(app);
    }
}

/// Tell the stack whether a fullscreen app is what shows: the focused
/// window is fullscreen and no shell view covers it. A view is any
/// container in a window that takes input (Home, Recent Apps, the
/// panel); the bars and edges don't count. Home over a fullscreen app
/// leaves the app focused underneath, so focus alone can't say.
/// `FullscreenEntered` and `FullscreenLeft` go out only when the answer
/// changes. [`apply`] runs it first, as any view opening or closing can
/// change it.
pub(crate) fn feed_fullscreen(app: &mut App) {
    if !app.has_resource::<SeenToplevels>() {
        return;
    }
    let shown = {
        let nav = app.resource::<Nav>();
        let covered = nav
            .windows
            .iter()
            .filter(|w| !w.no_input)
            .flat_map(|w| &w.containers)
            .any(|id| nav.stack.state(*id).visible());
        app.resource::<SeenToplevels>().fullscreen && !covered
    };
    let was = std::mem::replace(
        &mut app.resource_mut::<SeenToplevels>().fullscreen_shown,
        shown,
    );
    if shown == was {
        return;
    }
    let event = if shown {
        ExternalEvent::FullscreenEntered
    } else {
        ExternalEvent::FullscreenLeft
    };
    handle(app, event);
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    use mecha_wayland::mechanix_widgets::prelude::{FontBook, Text};
    use screen::{AppLaunched, Hidden, Screen, Shown, placeholder_page};
    use status_bar::GEIST_MONO_BYTES;

    use super::*;
    use crate::core::{
        AreaId, BOTTOM_EDGE, ContainerId, Direction, ExternalEvent, FADE, INSTANT, Input,
        NavConfig, OnExternal, Timing, container, swipe,
    };
    use crate::shell::apply::window_hidden;
    use crate::shell::apply::{
        ContainerShown, Nav, apply, keyboard_wanted, open_with_keyboard, set_open,
    };

    pub(crate) const HOME_AREA: AreaId = AreaId("home");
    pub(crate) const PANEL_AREA: AreaId = AreaId("panel");

    pub(crate) const HOME: ContainerId = ContainerId("home");
    pub(crate) const DRAWER: ContainerId = ContainerId("drawer");
    pub(crate) const NOTIFICATIONS: ContainerId = ContainerId("notifications");

    struct Label(&'static str);
    impl Screen for Label {
        fn build(&self, app: &mut App, parent: NodeId) -> NodeId {
            placeholder_page(app, parent, self.0)
        }
    }

    fn role(layer: Layer, namespace: &str) -> Role {
        Role::Layer(LayerRole {
            layer,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            exclusive_zone: 0,
            namespace: namespace.into(),
            keyboard_interactivity: KeyboardInteractivity::None,
            shell_role: None,
        })
    }

    /// Home with its drawer: opens with a quick bottom swipe and a fade.
    pub(crate) fn home_spec(home_open: bool) -> ContainerSpec {
        let home = container(HOME, Label("Home"))
            .open(swipe(BOTTOM_EDGE, Direction::Up, Timing::Quick), FADE)
            .child(
                container(DRAWER, Label("Drawer"))
                    .open_close(swipe(HOME_AREA, Direction::Up, Timing::Any), INSTANT),
            );
        if home_open {
            home.initially_open()
        } else {
            home
        }
    }

    pub(crate) fn module(home_open: bool) -> NavModule {
        module_with(home_spec(home_open))
    }

    /// The test windows, with `home` as the home window's container.
    pub(crate) fn module_with(home: ContainerSpec) -> NavModule {
        NavModule::new(NavConfig::default())
            .window(
                nav_window(
                    HOME_AREA,
                    role(Layer::Bottom, "home"),
                    LayoutStyle::default(),
                )
                .container(home),
            )
            .window(nav_window(
                BOTTOM_EDGE,
                role(Layer::Top, "bottom-edge"),
                LayoutStyle::default().height(px(20.0)),
            ))
            .window(
                nav_window(
                    PANEL_AREA,
                    role(Layer::Overlay, "panel"),
                    LayoutStyle::default(),
                )
                .container(container(NOTIFICATIONS, Label("Notifications"))),
            )
    }

    pub(crate) fn app_with(m: NavModule) -> App {
        let mut app = App::new();
        app.add_module(LayoutModule)
            .add_module(WindowModule)
            .add_module(PaintModule)
            .add_module(MechanixTheme::dark())
            .insert_resource(Atlas::new());
        let font = app
            .resource_mut::<Atlas>()
            .add_font(GEIST_MONO_BYTES)
            .expect("GeistMono loads");
        app.insert_resource(FontBook::new(font));
        // PresentationModule registers Role; it needs a live compositor.
        app.register_component::<Role>();
        // For the covers' PassInput; InteractivityModule registers it.
        app.register_component::<PassInput>();
        app.add_module(m);
        app.tick();
        app
    }

    pub(crate) fn node_of(app: &App, id: ContainerId) -> NodeId {
        app.resource::<Nav>().container(id).node
    }

    fn cover_of(app: &App, id: ContainerId) -> NodeId {
        app.resource::<Nav>().container(id).cover
    }

    pub(crate) fn display(app: &App, node: NodeId) -> Display {
        app.component::<LayoutStyle>(node).unwrap().display
    }

    /// Texts under `node` that are not inside another container's node.
    fn own_texts(app: &App, node: NodeId) -> usize {
        let others: Vec<NodeId> = [HOME, DRAWER, NOTIFICATIONS]
            .into_iter()
            .map(|id| node_of(app, id))
            .filter(|n| *n != node)
            .collect();
        app.descendants(node)
            .filter(|n| app.widget::<Text>(*n).is_some())
            .filter(|n| {
                let mut p = app.parent(*n);
                while let Some(a) = p {
                    if a == node {
                        return true;
                    }
                    if others.contains(&a) {
                        return false;
                    }
                    p = app.parent(a);
                }
                false
            })
            .count()
    }

    #[test]
    fn a_transparent_window_clears_to_transparent_and_the_rest_to_black() {
        let m = NavModule::new(NavConfig::default())
            .window(nav_window(
                HOME_AREA,
                role(Layer::Bottom, "home"),
                LayoutStyle::default(),
            ))
            .window(
                nav_window(
                    BOTTOM_EDGE,
                    role(Layer::Top, "bottom-edge"),
                    LayoutStyle::default().height(px(20.0)),
                )
                .transparent(),
            );
        let app = app_with(m);
        let clears: Vec<Color> = app
            .resource::<Windows>()
            .iter()
            .map(|w| app.widget::<Window>(w).unwrap().clear())
            .collect();
        assert_eq!(clears, vec![Color::BLACK, Color::TRANSPARENT]);
    }

    #[test]
    fn windows_spawn_in_declaration_order() {
        let app = app_with(module(true));
        let ids: Vec<_> = app.resource::<Windows>().iter().collect();
        assert_eq!(ids.len(), 3);
        let declared: Vec<_> = app
            .resource::<Nav>()
            .windows
            .iter()
            .map(|w| w.node)
            .collect();
        assert_eq!(ids, declared);
        let layers: Vec<_> = ids
            .iter()
            .map(
                |id| match app.component::<Role>(*id).expect("window has a Role") {
                    Role::Layer(l) => (l.layer, l.namespace.clone()),
                    _ => panic!("expected a layer role"),
                },
            )
            .collect();
        assert_eq!(
            layers,
            vec![
                (Layer::Bottom, "home".to_string()),
                (Layer::Top, "bottom-edge".to_string()),
                (Layer::Overlay, "panel".to_string()),
            ]
        );
    }

    #[test]
    fn windows_without_a_visible_container_are_hidden() {
        let app = app_with(module(true));
        let nav = app.resource::<Nav>();
        let w = |i: usize| nav.windows[i].node;
        // Home is open; the panel is closed; the strip is never asked.
        assert_eq!(window_hidden(nav), vec![(w(0), false), (w(2), true)]);
        let app = app_with(module(false));
        let nav = app.resource::<Nav>();
        assert_eq!(
            window_hidden(nav),
            vec![(nav.windows[0].node, true), (nav.windows[2].node, true)]
        );
    }

    /// Asked for once: hidden, the window cannot have the focus anyway.
    #[test]
    fn only_a_window_that_takes_the_keyboard_asks_for_it() {
        use KeyboardInteractivity as Ki;
        let keyboard = |takes: bool, home_open: bool| {
            let window = nav_window(HOME_AREA, role(Layer::Top, "home"), LayoutStyle::default())
                .container(home_spec(home_open));
            let window = if takes {
                window.takes_keyboard()
            } else {
                window
            };
            let app = app_with(NavModule::new(NavConfig::default()).window(window));
            let node = app.resource::<Nav>().windows[0].node;
            match app.component::<Role>(node) {
                Some(Role::Layer(role)) => role.keyboard_interactivity,
                _ => panic!("a layer window"),
            }
        };
        assert_eq!(keyboard(true, true), Ki::Exclusive);
        assert_eq!(keyboard(true, false), Ki::Exclusive);
        assert_eq!(keyboard(false, true), Ki::None);
    }

    #[test]
    fn a_window_opened_with_the_keyboard_has_it_until_it_hides() {
        use KeyboardInteractivity as Ki;
        let panel = container(NOTIFICATIONS, Label("Notifications"))
            .open_close(swipe(HOME_AREA, Direction::Down, Timing::Any), INSTANT);
        let mut app = app_with(
            NavModule::new(NavConfig::default()).window(
                nav_window(
                    PANEL_AREA,
                    role(Layer::Overlay, "panel"),
                    LayoutStyle::default(),
                )
                .container(panel),
            ),
        );
        let keyboard = |app: &App| keyboard_wanted(app.resource::<Nav>())[0].1;
        set_open(&mut app, &[(NOTIFICATIONS, true)]);
        assert_eq!(keyboard(&app), Ki::None, "left with the app");
        open_with_keyboard(&mut app, NOTIFICATIONS);
        assert_eq!(keyboard(&app), Ki::Exclusive);
        set_open(&mut app, &[(NOTIFICATIONS, true)]);
        assert_eq!(keyboard(&app), Ki::Exclusive, "still showing");
        set_open(&mut app, &[(NOTIFICATIONS, false)]);
        assert_eq!(keyboard(&app), Ki::None);
        set_open(&mut app, &[(NOTIFICATIONS, true)]);
        assert_eq!(keyboard(&app), Ki::None, "asked for each time");
    }

    #[test]
    fn screens_build_inside_their_container_nodes() {
        let app = app_with(module(true));
        for id in [HOME, DRAWER, NOTIFICATIONS] {
            assert_eq!(own_texts(&app, node_of(&app, id)), 1, "{id:?}");
        }
        let home = node_of(&app, HOME);
        let drawer = node_of(&app, DRAWER);
        assert!(app.descendants(home).any(|n| n == drawer));
        let windows = &app.resource::<Nav>().windows;
        assert_eq!(app.parent(home), Some(windows[0].node));
        assert_eq!(
            app.parent(node_of(&app, NOTIFICATIONS)),
            Some(windows[2].node)
        );
        // The cover is drawn over everything in its container, children too.
        let children = app.children(home).unwrap();
        assert_eq!(children.last(), Some(&cover_of(&app, HOME)));
    }

    #[test]
    fn closed_containers_are_hidden_nodes() {
        let app = app_with(module(true));
        assert_eq!(display(&app, node_of(&app, DRAWER)), Display::Hidden);
        assert_eq!(display(&app, node_of(&app, NOTIFICATIONS)), Display::Hidden);
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Flex);
    }

    /// Counts the `Shown` and `Hidden` its root node hears.
    #[derive(Clone, Default)]
    struct Heard {
        shown: Rc<Cell<u32>>,
        hidden: Rc<Cell<u32>>,
    }

    impl Heard {
        fn take(&self) -> (u32, u32) {
            (self.shown.replace(0), self.hidden.replace(0))
        }
    }

    struct Listener(Heard);

    impl Build for Listener {
        type Widget = Listener;
    }

    impl Widget for Listener {
        type Builder = Listener;

        fn build(b: Self, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
            let shown = b.0.shown.clone();
            s.on::<Shown>(me, move |_, _| shown.set(shown.get() + 1));
            let hidden = b.0.hidden.clone();
            s.on::<Hidden>(me, move |_, _| hidden.set(hidden.get() + 1));
            b
        }
    }

    impl Screen for Heard {
        fn build(&self, app: &mut App, parent: NodeId) -> NodeId {
            app.spawn(parent, Listener(self.clone())).id()
        }
    }

    /// A full swipe on the home window, with `dy` its travel.
    fn swipe_home(app: &mut App, dy: f32) {
        let t0 = Instant::now();
        let size = Size::new(600.0, 1000.0);
        let mut nav = app.resource_mut::<Nav>();
        nav.stack.handle(Input::Down {
            contact: 1,
            area: HOME_AREA,
            area_size: size,
            pos: Point { x: 300.0, y: 500.0 },
            t: t0,
        });
        for i in 1..=10u32 {
            nav.stack.handle(Input::Move {
                contact: 1,
                pos: Point {
                    x: 300.0,
                    y: 500.0 + dy * i as f32 / 10.0,
                },
                t: t0 + Duration::from_millis(16 * i as u64),
            });
        }
        nav.stack.handle(Input::Up {
            contact: 1,
            t: t0 + Duration::from_millis(160),
        });
    }

    #[test]
    fn screens_hear_shown_and_hidden() {
        let heard = Heard::default();
        let home = container(HOME, Label("Home")).initially_open().child(
            container(DRAWER, heard.clone())
                .open_close(swipe(HOME_AREA, Direction::Up, Timing::Any), INSTANT),
        );
        let mut app = app_with(module_with(home));
        // Closed at startup: one Hidden, no Shown.
        assert_eq!(heard.take(), (0, 1));

        swipe_home(&mut app, -200.0);
        apply(&mut app);
        app.flush();
        assert_eq!(display(&app, node_of(&app, DRAWER)), Display::Flex);
        assert_eq!(heard.take(), (1, 0));

        apply(&mut app);
        app.flush();
        assert_eq!(heard.take(), (0, 0), "no change, no event");

        swipe_home(&mut app, 200.0);
        apply(&mut app);
        app.flush();
        assert_eq!(display(&app, node_of(&app, DRAWER)), Display::Hidden);
        assert_eq!(heard.take(), (0, 1));
    }

    #[derive(Default)]
    struct Signalled(Vec<ContainerShown>);
    impl Resource for Signalled {}

    #[test]
    fn containers_signal_shown_and_hidden_by_id() {
        let home = container(HOME, Label("Home")).initially_open().child(
            container(DRAWER, Label("Drawer"))
                .open_close(swipe(HOME_AREA, Direction::Up, Timing::Any), INSTANT),
        );
        let mut app = app_with(module_with(home));
        app.init_resource::<Signalled>()
            .system(|app: &mut App, s: &ContainerShown| app.resource_mut::<Signalled>().0.push(*s));

        swipe_home(&mut app, -200.0);
        apply(&mut app);
        app.flush();
        swipe_home(&mut app, 200.0);
        apply(&mut app);
        app.flush();
        let shown = |id, shown| ContainerShown { id, shown };
        assert_eq!(
            app.resource::<Signalled>().0,
            [shown(DRAWER, true), shown(DRAWER, false)]
        );
    }

    #[test]
    fn the_bar_hides_only_while_a_fullscreen_app_shows() {
        const BAR_AREA: AreaId = AreaId("bar");
        const BAR: ContainerId = ContainerId("bar");
        let home = home_spec(false)
            .open(OnExternal(ExternalEvent::LastWindowClosed), INSTANT)
            .close(OnExternal(ExternalEvent::WindowOpened), INSTANT);
        let bar = container(BAR, Label("Bar"))
            .initially_open()
            .close(OnExternal(ExternalEvent::FullscreenEntered), INSTANT)
            .open(OnExternal(ExternalEvent::FullscreenLeft), INSTANT);
        let m = module_with(home).window(
            nav_window(
                BAR_AREA,
                role(Layer::Overlay, "bar"),
                LayoutStyle::default().height(px(20.0)),
            )
            .container(bar)
            .no_input(),
        );
        let mut app = app_with(m);
        assert_eq!(display(&app, node_of(&app, BAR)), Display::Flex);

        // A fullscreen app takes the focus, nothing over it.
        app.resource_mut::<SeenToplevels>().fullscreen = true;
        apply(&mut app);
        assert_eq!(display(&app, node_of(&app, BAR)), Display::Hidden);

        // Home over it: the bar is back, though the app keeps the focus.
        feed(&mut app, ExternalEvent::LastWindowClosed);
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Flex);
        assert_eq!(display(&app, node_of(&app, BAR)), Display::Flex);

        // Back to the app: out of the way again.
        feed(&mut app, ExternalEvent::WindowOpened);
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Hidden);
        assert_eq!(display(&app, node_of(&app, BAR)), Display::Hidden);
    }

    #[test]
    fn app_launched_closes_home() {
        let home = home_spec(true).close(OnExternal(ExternalEvent::AppLaunched), INSTANT);
        let mut app = app_with(module_with(home));
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Flex);
        app.signal(AppLaunched);
        app.flush();
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Hidden);
    }

    /// A screen's launch placeholder signals open and close what opens and
    /// closes on them.
    #[test]
    fn the_launch_placeholder_signals_open_and_close_it() {
        let home = home_spec(false)
            .open(OnExternal(ExternalEvent::LaunchPlaceholderUp), INSTANT)
            .close(OnExternal(ExternalEvent::LaunchPlaceholderDown), INSTANT);
        let mut app = app_with(module_with(home));
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Hidden);
        app.signal(LaunchPlaceholderUp);
        app.flush();
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Flex);
        app.signal(LaunchPlaceholderDown);
        app.flush();
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Hidden);
    }

    /// An external event the host feeds, such as the session locking,
    /// closes what closes on it.
    #[test]
    fn a_fed_external_event_closes_what_closes_on_it() {
        let home = home_spec(true).close(OnExternal(ExternalEvent::Locked), INSTANT);
        let mut app = app_with(module_with(home));
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Flex);
        app.signal(NavExternal(ExternalEvent::Locked));
        app.flush();
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Hidden);
    }

    /// The compositor leaving home by itself closes it, heard at a home
    /// window only.
    #[test]
    fn home_left_closes_home_heard_at_a_home_window() {
        let home = home_spec(true).close(OnExternal(ExternalEvent::HomeLeft), INSTANT);
        let m = NavModule::new(NavConfig::default())
            .window(
                nav_window(
                    HOME_AREA,
                    role(Layer::Bottom, "home"),
                    LayoutStyle::default(),
                )
                .container(home)
                .home(),
            )
            .window(nav_window(
                BOTTOM_EDGE,
                role(Layer::Top, "bottom-edge"),
                LayoutStyle::default(),
            ));
        let mut app = app_with(m);
        let (home_window, edge) = {
            let nav = app.resource::<Nav>();
            (nav.windows[0].node, nav.windows[1].node)
        };
        app.emit(ShowingHome { showing: false }, edge);
        app.flush();
        assert_eq!(
            display(&app, node_of(&app, HOME)),
            Display::Flex,
            "not home"
        );

        app.emit(ShowingHome { showing: true }, home_window);
        app.flush();
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Flex);

        app.emit(ShowingHome { showing: false }, home_window);
        app.flush();
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Hidden);
    }

    #[test]
    fn app_launched_hides_child_screen() {
        let heard = Heard::default();
        let home = container(HOME, Label("Home"))
            .initially_open()
            .close(OnExternal(ExternalEvent::AppLaunched), INSTANT)
            .child(
                container(DRAWER, heard.clone())
                    .initially_open()
                    .open_close(swipe(HOME_AREA, Direction::Up, Timing::Any), INSTANT),
            );
        let mut app = app_with(module_with(home));
        assert_eq!(display(&app, node_of(&app, DRAWER)), Display::Flex);
        heard.take();
        app.signal(AppLaunched);
        app.flush();
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Hidden);
        assert_eq!(display(&app, node_of(&app, DRAWER)), Display::Hidden);
        assert_eq!(heard.take(), (0, 1));
    }

    #[test]
    fn cover_follows_visual() {
        let mut app = app_with(module(false));
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Hidden);
        {
            let mut nav = app.resource_mut::<Nav>();
            let t0 = Instant::now();
            let size = Size::new(600.0, 20.0);
            nav.stack.handle(Input::Down {
                contact: 1,
                area: BOTTOM_EDGE,
                area_size: size,
                pos: Point { x: 300.0, y: 10.0 },
                t: t0,
            });
            for i in 1..=12u32 {
                nav.stack.handle(Input::Move {
                    contact: 1,
                    pos: Point {
                        x: 300.0,
                        y: 10.0 - 10.0 * i as f32,
                    },
                    t: t0 + Duration::from_millis(8 * i as u64),
                });
            }
            nav.stack.handle(Input::Up {
                contact: 1,
                t: t0 + Duration::from_millis(96),
            });
            nav.stack.handle(Input::Tick {
                dt: Duration::from_millis(80),
            });
        }
        apply(&mut app);
        let cover = app.resource::<Nav>().stack.visual(HOME).cover;
        assert_eq!(cover, 0.5);
        assert_eq!(display(&app, node_of(&app, HOME)), Display::Flex);
        match app.component::<Paint>(cover_of(&app, HOME)).unwrap() {
            Paint::Quad(q) => {
                assert_eq!(q.color.a, cover);
                assert!(!q.is_opaque);
            }
            _ => panic!("cover paints a quad"),
        }
    }
}
