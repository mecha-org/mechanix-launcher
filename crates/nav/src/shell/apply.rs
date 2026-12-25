//! The `Nav` resource, and pushing the stack's state onto nodes and windows.

use std::collections::HashMap;
use std::rc::Rc;

use mecha_wayland::prelude::*;
use screen::{Hidden, Shown};

use crate::core::{AreaId, ContainerId, Final, Stack};

/// A nav window, in spawn order.
pub(crate) struct NavWindow {
    pub(crate) node: NodeId,
    /// The area its touches are tagged with.
    pub(crate) area: AreaId,
    /// A layer window, which can be hidden; not a toplevel.
    pub(crate) is_layer: bool,
    /// Every container in this window, children included, in z order.
    pub(crate) containers: Vec<ContainerId>,
    /// Takes no input: gets an empty input region on its first `Resized`.
    pub(crate) no_input: bool,
    /// Is home: shows over the apps while shown
    /// ([`WindowSpec::home`](super::WindowSpec::home)).
    pub(crate) home: bool,
    /// The keyboard interactivity it was spawned with.
    pub(crate) keyboard: KeyboardInteractivity,
    /// Opened by [`open_with_keyboard`]: takes the keyboard until it hides.
    pub(crate) keyboard_lent: bool,
}

/// Signalled when a container is shown or hidden, as its screen hears
/// `Shown` or `Hidden`: for the host, which sees containers by id rather
/// than by screen node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerShown {
    pub id: ContainerId,
    pub shown: bool,
}
impl Signal for ContainerShown {}

/// What a [`NavModule::action`](super::NavModule::action) runs.
pub(crate) type Action = Rc<dyn Fn(&mut App)>;

/// The nodes a container was built into.
pub(crate) struct ContainerNodes {
    pub(crate) id: ContainerId,
    /// Index into [`Nav::windows`].
    pub(crate) window: usize,
    /// Holds the screen and any child containers' nodes.
    pub(crate) node: NodeId,
    /// The node the screen's `build` returned: hears `Shown` and `Hidden`.
    pub(crate) screen: NodeId,
    /// The black cover, the container node's last child.
    pub(crate) cover: NodeId,
}

/// Everything the nav shell owns at run time.
pub(crate) struct Nav {
    pub(crate) stack: Stack,
    pub(crate) windows: Vec<NavWindow>,
    /// In z order.
    pub(crate) containers: Vec<ContainerNodes>,
    /// Each nav window's last `Resized` size.
    pub(crate) sizes: HashMap<NodeId, Size>,
    /// Contacts currently pressed on a nav window.
    pub(crate) pressed: Vec<u32>,
    /// When the stack was last ticked; `None` while nothing animates.
    pub(crate) last_tick: Option<std::time::Instant>,
    /// Each stack action's callback, by action index.
    pub(crate) actions: Vec<Action>,
}
impl Resource for Nav {}

impl Nav {
    pub(crate) fn container(&self, id: ContainerId) -> &ContainerNodes {
        self.containers
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("unknown container {id:?}"))
    }
}

/// The cover's paint at `alpha`: blended, so the content shows through.
pub(crate) fn cover_paint(alpha: f32) -> Paint {
    Paint::Quad(Quad {
        is_opaque: false,
        ..Quad::new(Color::BLACK.with_alpha(alpha))
    })
}

/// Whether any of `w`'s containers is visible.
fn shown(nav: &Nav, w: &NavWindow) -> bool {
    w.containers.iter().any(|id| nav.stack.state(*id).visible())
}

/// Whether each layer window with containers is to be hidden: while none
/// of them is [`shown`]. Windows without containers (the strips),
/// toplevels and home are left out: home stays below the apps, shown, so
/// showing home over them waits on no frame of it.
pub(crate) fn window_hidden(nav: &Nav) -> Vec<(NodeId, bool)> {
    nav.windows
        .iter()
        .filter(|w| !w.containers.is_empty() && w.is_layer && !w.home)
        .map(|w| (w.node, !shown(nav, w)))
        .collect()
}

/// The keyboard interactivity each layer window is to have.
pub(crate) fn keyboard_wanted(nav: &Nav) -> Vec<(NodeId, KeyboardInteractivity)> {
    nav.windows
        .iter()
        .filter(|w| w.is_layer)
        .map(|w| {
            let wanted = if w.keyboard_lent {
                KeyboardInteractivity::Exclusive
            } else {
                w.keyboard
            };
            (w.node, wanted)
        })
        .collect()
}

/// Takes the keyboard back from the windows that are no longer shown.
fn end_keyboard_loans(nav: &mut Nav) {
    for i in 0..nav.windows.len() {
        if nav.windows[i].keyboard_lent && !shown(nav, &nav.windows[i]) {
            nav.windows[i].keyboard_lent = false;
        }
    }
}

/// Pushes the stack's state onto every container node, cover and window,
/// and asks for a frame on each window with an animating container.
/// A container whose display changes has `Shown` or `Hidden` emitted at
/// its screen.
/// A window with no visible container is hidden, keeping its surface, and
/// shown again when one is ([`Surfaces::set_hidden`]). A home window shows
/// home over the apps while shown ([`Surfaces::set_showing_home`]).
/// Clears the tick clock once nothing animates, however the animation
/// ended, so the next one starts from a zero tick.
pub(crate) fn apply(app: &mut App) {
    // Whatever just opened or closed may cover a fullscreen app or
    // uncover one: the stack hears that first.
    super::module::feed_fullscreen(app);
    {
        let mut nav = app.resource_mut::<Nav>();
        if nav.stack.animating().is_empty() {
            nav.last_tick = None;
        }
        end_keyboard_loans(&mut nav);
    }
    let (containers, windows, homes, keyboards, frames) = {
        let nav = app.resource::<Nav>();
        let containers: Vec<_> = nav
            .containers
            .iter()
            .map(|c| {
                let display = if nav.stack.state(c.id).visible() {
                    Display::Flex
                } else {
                    Display::Hidden
                };
                (
                    c.id,
                    c.node,
                    c.screen,
                    c.cover,
                    display,
                    nav.stack.visual(c.id).cover,
                )
            })
            .collect();
        let windows = window_hidden(nav);
        let homes: Vec<(NodeId, bool)> = nav
            .windows
            .iter()
            .filter(|w| w.home)
            .map(|w| (w.node, shown(nav, w)))
            .collect();
        let mut frames: Vec<NodeId> = Vec::new();
        for id in nav.stack.animating() {
            let window = nav.windows[nav.container(id).window].node;
            if !frames.contains(&window) {
                frames.push(window);
            }
        }
        (containers, windows, homes, keyboard_wanted(nav), frames)
    };

    for (id, node, screen, cover, display, alpha) in containers {
        if app.component::<LayoutStyle>(node).unwrap().display != display {
            app.component_mut::<LayoutStyle>(node).unwrap().display = display;
            let shown = display == Display::Flex;
            if shown {
                app.emit(Shown, screen);
            } else {
                app.emit(Hidden, screen);
            }
            app.signal(ContainerShown { id, shown });
        }
        let paint = cover_paint(alpha);
        if *app.component::<Paint>(cover).unwrap() != paint {
            *app.component_mut::<Paint>(cover).unwrap() = paint;
        }
    }

    if app.has_resource::<Surfaces>() {
        let (mut surfaces, mut wl) = app.query::<(ResMut<Surfaces>, ResMut<Wayland>)>();
        // Before the show, so a window opened with the keyboard has it from
        // its first frame.
        for (window, keyboard) in keyboards {
            surfaces.set_keyboard_interactivity(window, keyboard, &mut wl);
        }
        // Asking every apply is fine: the same state sends nothing, and a
        // window spawned this tick has no entry yet, so it starts hidden or
        // shown as asked, with no flash.
        for (window, hidden) in windows {
            surfaces.set_hidden(window, hidden, &mut wl);
        }
        // Home shows over the apps while shown; the same state sends
        // nothing, here too.
        for (window, showing) in homes {
            surfaces.set_showing_home(window, showing, &mut wl);
        }
    }

    for window in frames {
        app.signal(RequestFrame(window));
    }
}

/// Opens and closes containers for the host, in order, and shows the
/// result at once: for what asks for a screen by name, such as a keyboard
/// shortcut. Opening one opens what holds it; one already so is left alone.
pub fn set_open(app: &mut App, moves: &[(ContainerId, bool)]) {
    {
        let mut nav = app.resource_mut::<Nav>();
        for &(id, open) in moves {
            nav.stack.set_open(id, open);
        }
    }
    apply(app);
}

/// Opens `id` as [`set_open`] does, and gives its window the keyboard until
/// it hides: for a panel opened by key, that leaves the keyboard with the
/// app when swiped open.
pub fn open_with_keyboard(app: &mut App, id: ContainerId) {
    {
        let mut nav = app.resource_mut::<Nav>();
        let window = nav.container(id).window;
        nav.windows[window].keyboard_lent = true;
    }
    set_open(app, &[(id, true)]);
}

/// Whether `id` is open, or on its way there.
pub fn is_open(app: &App, id: ContainerId) -> bool {
    app.resource::<Nav>().stack.state(id).target == Final::Open
}

/// Whether `window` is one of nav's, rather than a dialog's or another
/// component's.
pub fn is_nav_window(app: &App, window: NodeId) -> bool {
    app.resource::<Nav>()
        .windows
        .iter()
        .any(|w| w.node == window)
}

/// Records a nav window's size and, on a `no_input` window's first
/// resize, gives it an empty input region.
pub(crate) fn on_resized(app: &mut App, e: &Emitted<Resized>) {
    let mut fresh_no_input = Vec::new();
    {
        let mut nav = app.resource_mut::<Nav>();
        for &target in e.targets.iter() {
            let Some(no_input) = nav
                .windows
                .iter()
                .find(|w| w.node == target)
                .map(|w| w.no_input)
            else {
                continue;
            };
            let first = nav.sizes.insert(target, e.event.size).is_none();
            if first && no_input {
                fresh_no_input.push(target);
            }
        }
    }
    if fresh_no_input.is_empty() || !app.has_resource::<Surfaces>() {
        return;
    }
    let (mut surfaces, mut wl) = app.query::<(ResMut<Surfaces>, ResMut<Wayland>)>();
    for window in fresh_no_input {
        surfaces.set_input_region(window, Some(&[]), &mut wl);
    }
}
