//! Home's screen and widget-level horizontal gesture handling.
//!
//! Home holds a fixed, ordered list of pages, each with a temporary icon to
//! distinguish it. Home tracks one contact at a time and claims horizontal drags. Releasing to the left shows
//! the next page; releasing to the right shows the previous one, without
//! wrapping at either end. Switching is instant: only the active page is shown.
//!
//! Once a horizontal drag is claimed, any nonzero final horizontal displacement
//! selects its direction; there is no additional distance or velocity threshold.
//! Vertical gestures remain unclaimed here so other handlers, including shell
//! navigation, can interpret them.
//!
//! By key, a move past the last item on a side turns the page the same way.
//!
//! Each page also holds a grid of item wrappers. A long press toggles the
//! page's Edit mode: items then follow the finger with live rearrangement
//! previews, and each item's × button requests its removal.

use apps::IconCache;
use mecha_wayland::prelude::*;
use screen::Screen;

mod page;
use page::*;

mod grid;
mod items;
mod stats;
mod widgets;

/// Movement in logical pixels before choosing an axis, not a page-switch
/// distance. Either axis must exceed this threshold before it can lock.
const AXIS_LOCK_THRESHOLD: f32 = 10.0;

/// Builds Home under the supplied parent; the host owns the window and
/// installs layout, paint, interactivity, timers, the theme, an atlas, a
/// FontBook, and the apps' `RegistryModule`, whose registry is the list
/// home's tiles are built from.
pub struct HomeScreen;

impl Screen for HomeScreen {
    fn build(&self, app: &mut App, parent: NodeId) -> NodeId {
        // Before the pages: their widgets watch stats as they build.
        stats::install(app, parent);
        media_widgets::install(app);

        // TODO: make apps module so that we don't have to run all this
        // manually.
        apps::starting::install(app);
        apps::placeholder::install(app);

        // The icon cache: home's tiles and the drawer's rows share it;
        // the drawer usually created it first, so only make one if none
        // exists yet.
        if !app.has_resource::<IconCache>() {
            let cache = IconCache::new(&mut app.resource_mut::<Atlas>());
            app.insert_resource(cache);
        }

        app.system(page::raise_item)
            .system(fit_grid)
            .system(open_app)
            .system(on_move_unhandled)
            .system(widgets::media_player::on_media_signal)
            .system(widgets::media_player::seed_media)
            .system(widgets::media_player::open_player_app);
        app.spawn(
            parent,
            Carousel {
                drag: None,
                pages: Vec::new(),
                active_page: 0,
                grid_fitted: false,
            },
        )
        .id()
    }
}

// this is only here because it needs to be registered as a system so App Icon
// can use it. Registered on the HomeScreen instead so we have access to &mut
// app and also so that there's a separation between this and the carousel.
fn open_app(app: &mut App, e: &widgets::OpenApp) {
    let open = apps::open(app, &e.entry, e.icon);
    tracing::info!(entry = %e.entry.id, ?open, "open app");
    if let apps::Open::Activated(window) = open {
        apps::bring_forward(app, window);
    }
}

/// One press, tracked until its matching release or cancellation.
struct Drag {
    contact: ContactId,
    /// Window-local position of the original press; deltas are measured from it.
    start_point: Point,
    axis: gestures::AxisLock,
    /// Home successfully took ownership. Prevents repeated claims and logs.
    claimed: bool,
}

/// The persistent screen widget; its pending gesture is independent of layout.
struct Carousel {
    /// The contact currently being tracked, even before an axis is chosen.
    /// `None` means Home is not tracking a gesture and can accept a new press;
    /// this is the initial state and is restored on matching release or cancellation.
    drag: Option<Drag>,
    /// Persistent page nodes in navigation order; switching preserves their state.
    pages: Vec<Handle<HomePage>>,
    /// Index of the only visible page. Starts at the first page and never wraps.
    // TODO: Reset the page being left to Normal mode when horizontal paging commits.
    active_page: usize,
    /// The pages have been sent their fitted grid. Happens once.
    grid_fitted: bool,
}

impl Build for Carousel {
    type Widget = Carousel;
}

impl Widget for Carousel {
    type Builder = Carousel;

    fn build(mut b: Self, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .center()
            .width(percent(100.0))
            .height(percent(100.0));
        *s.component_mut::<Paint>(me).unwrap() = Paint::Quad(Quad::new(Color::TRANSPARENT));

        s.on::<Press>(me, on_press);
        s.on::<Release>(me, on_release);
        s.on::<PressCancelled>(me, on_press_cancelled);
        s.on::<PressMoved>(me, on_press_moved);
        s.on::<TurnPage>(me, |ctx, e| turn_page(ctx, *e));

        // Temporary icon makes each page visually distinct; the first page
        // carries the demonstration widgets.
        let pages = [
            (assets::icons::COMET_LOGO, true),
            (assets::icons::APP, false),
        ];
        // Pages are fixed, so each draws its own pips once at build.
        // TODO: Rebuild the pips if pages are ever added or removed.
        for (index, (svg_icon, debug_items)) in pages.into_iter().enumerate() {
            b.pages.push(s.spawn(
                me,
                HomePageBuilder {
                    svg_icon,
                    debug_items,
                    index,
                    page_count: pages.len(),
                },
            ));
        }

        // Pages build hidden; Home selects the initially visible one.
        s.component_mut::<LayoutStyle>(b.pages[0]).unwrap().display = Display::Flex;
        b
    }
}

/// Observe a press without claiming it: children can still receive a tap.
fn on_press(ctx: &mut Context<'_, Carousel>, e: &Press) {
    let home = ctx.me();
    if home.drag.is_some() {
        // Another contact already drives this gesture.
        return;
    }

    home.drag = Some(Drag {
        contact: e.contact,
        start_point: e.position,
        axis: gestures::AxisLock::new(AXIS_LOCK_THRESHOLD),
        claimed: false,
    });
}

/// End the matching gesture and switch one page in its final horizontal
/// direction. Unclaimed gestures, zero displacement, and outward swipes at
/// the first/last page leave visibility unchanged.
fn on_release(ctx: &mut Context<'_, Carousel>, e: &Release) {
    // Clear only the driving contact, including when a later check returns.
    let Some(drag) = ctx.me().drag.take_if(|drag| drag.contact == e.contact) else {
        return;
    };
    if !drag.claimed {
        return;
    }
    let dx = e.position.x - drag.start_point.x;
    if dx < 0.0 {
        turn_page(ctx, TurnPage::Next);
    } else if dx > 0.0 {
        turn_page(ctx, TurnPage::Previous);
    }
}

/// Show the page beside the active one, if there is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TurnPage {
    Next,
    Previous,
}
impl Event for TurnPage {}

/// A move Left or Right that leads nowhere on home's page turns it. The
/// drawer shares home's window: a move from an item in it isn't home's.
fn on_move_unhandled(app: &mut App, e: &MoveUnhandled) {
    let turn = match e.direction {
        NavDirection::Right => TurnPage::Next,
        NavDirection::Left => TurnPage::Previous,
        NavDirection::Up | NavDirection::Down => return,
    };
    let home = app
        .descendants(e.window)
        .find(|&id| app.widget::<Carousel>(id).is_some());
    let Some(home) = home else {
        return;
    };
    // From nothing: the page shown has no items.
    if e.from
        .is_none_or(|item| app.ancestors(item).any(|a| a == home))
    {
        app.emit(turn, home);
    }
}

/// Switch to the neighbouring page and put the navigation focus on it. A
/// no-op at the first and last page.
fn turn_page(ctx: &mut Context<'_, Carousel>, turn: TurnPage) {
    let home = ctx.me();
    let from = home.active_page;
    let to = match turn {
        TurnPage::Next => from + 1,
        TurnPage::Previous => from.wrapping_sub(1),
    };
    let Some(&target) = home.pages.get(to) else {
        return;
    };
    let current = home.pages[from];
    home.active_page = to;
    tracing::info!("Changed from page {} to page {}", from, to);

    ctx.at(current)
        .unwrap()
        .component_mut::<LayoutStyle>()
        .unwrap()
        .display = Display::Hidden;
    ctx.at(target)
        .unwrap()
        .component_mut::<LayoutStyle>()
        .unwrap()
        .display = Display::Flex;

    let grid = ctx.widget::<HomePage>(target).unwrap().grid;
    ctx.signal(FocusItem(grid.id()));
}

/// Lock direction using total displacement, then claim horizontal movement
/// once. Claiming cancels other captured nodes' presses, preventing child taps.
fn on_press_moved(ctx: &mut Context<'_, Carousel>, e: &PressMoved) {
    let home = ctx.me();
    let Some(drag) = home.drag.as_mut() else {
        return;
    };

    if drag.contact != e.contact || drag.claimed {
        return;
    }

    let dx = e.position.x - drag.start_point.x;
    let dy = e.position.y - drag.start_point.y;

    match drag.axis.update(dx, dy) {
        None => {} // Not enough movement to choose an axis yet.
        Some(gestures::Axis::Horizontal) => {
            if ctx.claim_contact(e.contact) {
                // Claiming changes capture immediately; cancellation handlers
                // for the other nodes are queued, so our drag still exists.
                ctx.me().drag.as_mut().unwrap().claimed = true;
                tracing::info!("Claimed horizontal swipe with contact: {:?}", e.contact);
            }
        }
        Some(gestures::Axis::Vertical) => {} // The axis stays vertical for this press.
    }
}

/// A cancelled press receives no release. Clear it here so the next press
/// can start, including when a child claims the contact for its own gesture.
fn on_press_cancelled(ctx: &mut Context<'_, Carousel>, e: &PressCancelled) {
    let home = ctx.me();
    if home
        .drag
        .as_ref()
        .is_some_and(|drag| drag.contact == e.contact)
    {
        home.drag = None;
    }
}

#[cfg(test)]
#[path = "../tests/unit/home.rs"]
mod tests;

/// Once the window has its real size, fit every page's grid to it, once.
///
/// A window is content-sized until the compositor configures it, and its
/// first layouts say nothing about the screen. So wait for the window to
/// have a definite size in pixels, and for layout to have used it, then
/// size the grid from the carousel: every page fills it.
// TODO: Decide whether Home follows rotation. Today the grid keeps the
// shape it was first fitted to.
fn fit_grid(app: &mut App, _: &LayoutDone) {
    let pending: Vec<(NodeId, Vec<NodeId>)> = app
        .widgets::<Carousel>()
        .filter(|(_, carousel)| !carousel.grid_fitted)
        .map(|(id, carousel)| (id, carousel.pages.iter().map(|page| page.id()).collect()))
        .collect();
    for (id, pages) in pending {
        if !window_is_settled(app, id) {
            continue;
        }
        let Some(rect) = app
            .component::<ComputedLayout>(id)
            .map(|layout| layout.rect)
        else {
            continue;
        };
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            continue;
        }
        let grid_size = page::grid_size_for(Size::new(rect.width(), rect.height()));
        app.widget_mut::<Carousel>(id).unwrap().grid_fitted = true;
        app.emit(FitGrid(grid_size), pages);
    }
}

/// The node's window has a size in pixels, not one from its content, and
/// the last layout pass gave it that size. Layout snaps edges to whole
/// pixels, so a fractional size is matched to within one.
fn window_is_settled(app: &App, node: NodeId) -> bool {
    let Some(&InWindow(Some(window))) = app.component::<InWindow>(node) else {
        return false;
    };
    let (Some(style), Some(layout)) = (
        app.component::<LayoutStyle>(window),
        app.component::<ComputedLayout>(window),
    ) else {
        return false;
    };
    match (style.width, style.height) {
        (Val::Px(width), Val::Px(height)) => {
            (layout.rect.width() - width).abs() <= 1.0
                && (layout.rect.height() - height).abs() <= 1.0
        }
        _ => false,
    }
}
