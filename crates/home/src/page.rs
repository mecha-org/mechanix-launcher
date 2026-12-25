//! A full-size home page with percentage-positioned items and cell occupancy.
//!
//! Item placements are authoritative; occupancy maps each covered cell to an
//! index in the page's item vector. A centred SVG temporarily identifies the page.
//! A drag changes wrapper styles immediately, but only commits placements and
//! occupancy on release. Cancellation restores the original arrangement.
//! A long press toggles Edit mode, where a press on an item grabs it directly
//! and each item's × button requests its removal. While editing, each item
//! takes the presses over it away from its widget content and routes them
//! here (see [`HomeItem`]); editing never changes the grid's size.

use apps::{DesktopApp, IconCache, IconDirs, Registry};

use crate::grid::{self, GridSize, Occupancy};
use crate::items::*;
use crate::widgets;

use mecha_wayland::mechanix_widgets::prelude::{
    Button, ButtonContextExt, ButtonSize, ButtonVariant, button,
};
use mecha_wayland::prelude::*;
use std::time::Duration;

/// Longer side of the page icon, in logical pixels.
const LOGO_SIZE: u32 = 120;
/// Diameter of the debug mode toggle, in logical pixels. It floats over
/// the page's bottom-right corner, so it never moves the grid. Small
/// enough that a 1×1 item in the bottom-right cell keeps its bottom and
/// right handles reachable beside it, down to the smallest cells.
const DEBUG_BUTTON_SIZE: f32 = 44.0;
/// Space between the debug mode toggle and the page's right and bottom
/// edges, in logical pixels.
const DEBUG_BUTTON_MARGIN: f32 = 4.0;
/// Rasterized size of the debug toggle's icons: the Large button's
/// icon size.
const DEBUG_ICON_SIZE: u32 = 22;
/// Least height kept below the grid for the page pips, in logical pixels.
/// The grid is the largest rectangle of its shape that leaves at least
/// this much; any extra height also goes to the pips. It also keeps items near the
/// bottom clear of the screen edge, where their edit controls sit.
const PIP_BAND: f32 = 24.0;
/// Diameter of one page pip, in logical pixels.
const PIP_SIZE: f32 = 6.0;
/// Space between neighbouring pips, in logical pixels.
const PIP_GAP: f32 = 8.0;
/// Opacity of the pips for pages other than this one.
const INACTIVE_PIP_ALPHA: f32 = 0.38;
/// How long a press must stay within the slop before it toggles the page's mode.
const LONG_PRESS_DELAY: Duration = Duration::from_millis(250);
/// Maximum pending long-press movement, in logical pixels.
const LONG_PRESS_SLOP: f32 = 5.0;

/// Supplies the temporary identifying icon for a page.
pub(crate) struct HomePageBuilder {
    /// Embedded SVG bytes used to distinguish pages.
    /// Assets loaded with `include_bytes!()` have a `'static` lifetime.
    // TODO: Replace the identifying icon with wallpaper.
    pub(super) svg_icon: &'static [u8],
    /// Populate this page with the temporary demonstration widgets.
    pub(super) debug_items: bool,
    /// This page's position in Home's page order, highlighted among the pips.
    pub(super) index: usize,
    /// How many pages Home holds: one pip each.
    pub(super) page_count: usize,
}
impl Build for HomePageBuilder {
    type Widget = HomePage;
}

/// How the page interprets presses. A long press toggles between them;
/// each mode handles the same state differently.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub(super) enum PageMode {
    /// Taps pass through to children; a long press enters Edit.
    Normal,
    /// A press on an item's content grabs it directly; the × button is shown.
    Edit,
    /// Only resize handles do anything; the × is hidden. The debug button
    /// toggles in and out until the real gesture exists.
    Resize,
}

/// Emit to HomeItems whenever we change modes.
pub(super) struct HomePageModeChanged(pub(super) PageMode);
impl Event for HomePageModeChanged {}

/// Gives the page its grid's rows and columns, once the space it has is
/// known. Sent once at startup; the counts are fixed from then on.
pub(super) struct FitGrid(pub(super) GridSize);
impl Event for FitGrid {}

/// The grid that fits a page of this size: the page less the pips' band.
/// The same in every mode: the editing controls draw over the items and
/// the debug toggle sits in the pips' band.
pub(super) fn grid_size_for(page: Size) -> GridSize {
    GridSize::fit(Size::new(page.width, page.height - PIP_BAND))
}

/// A pending or recognized mode-toggle press.
struct LongPress {
    /// The contact being tracked.
    contact: ContactId,
    /// Window-local position of the original press; deltas are measured from it.
    start_point: Point,
    /// Latest position within the slop, so starting a drag follows the finger.
    position: Point,
    /// The page successfully took ownership. Prevents repeated mode toggles.
    claimed: bool,
    /// An item grabbed this press and forwards its events here, so the
    /// page cannot (and need not) claim it.
    forwarded: bool,
}

/// What the claimed contact is doing to the dragged item. Picks the
/// candidate formula and which node's insets follow the finger.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum DragKind {
    /// The wrapper follows the finger in pixels; the candidate is the
    /// nearest anchor for its unchanged footprint.
    Move,
    /// One edge follows the finger; the candidate is the new footprint.
    /// The wrapper stays at its committed footprint while the frame
    /// previews the live boundary between the cell snaps.
    Resize(HandleEdge),
}

/// An item drag in progress. Previews are not committed until release.
struct ItemDrag {
    /// The finger driving the drag.
    contact: ContactId,
    /// What that finger is doing: moving or resizing.
    kind: DragKind,
    /// Index into `items` of the dragged wrapper.
    item_index: usize,
    /// Where the finger grabbed, relative to the dragged reference: a
    /// Move's wrapper corner, or a Resize's current boundary. Either way
    /// the reference then follows the finger's exact delta.
    grab_offset: Point,
    /// Committed placements when the drag started; the rollback target.
    original: Vec<Placement>,
    /// The placement the item would get if released now. Rearrangement runs
    /// only when it changes.
    candidate: Placement,
    /// None means the current candidate cannot be arranged by our grid policy.
    preview: Option<Vec<Placement>>,
}

/// Page content: a background icon and items placed on a grid of square
/// cells.
/// Builds hidden; Home owns which page is displayed.
pub(crate) struct HomePage {
    /// Item nodes in index order. Occupancy entries refer to this vector.
    items: Vec<Handle<HomeItem>>,
    /// Row-major cell ownership: `None` is empty; `Some(index)` refers to
    /// `items[index]`. A multi-cell item repeats its index across its footprint.
    /// Rebuild after adding, removing, reordering, or changing item placements.
    /// Every stored item index must fit in `u8`.
    occupancy: Occupancy,
    /// The grid's rows and columns. Square until [`FitGrid`] gives the
    /// counts that fit the page, then fixed.
    grid_size: GridSize,
    /// Current mode. A long press toggles it; press handling differs per mode.
    mode: PageMode,
    /// Pending or recognized mode-toggle press; separate from item dragging.
    long_press: Option<LongPress>,
    /// One-shot timer restarted for each eligible press; runs only while
    /// `long_press` is `Some`.
    long_press_timer: TimerId,
    /// The item drag in progress, if any.
    drag: Option<ItemDrag>,
    /// The grid: the positioning parent of the logo and the items, and the
    /// group the navigation focus moves in.
    pub(super) grid: Handle<Div>,
    /// Debug-only toggle between Edit and Resize, floating over the page's
    /// bottom-right corner and shown only while editing; `None` on real
    /// pages. Its icon always shows the mode a click switches to.
    // TODO: REMOVE with the real resize entry gesture.
    debug_button: Option<DebugButton>,
    /// A press on the debug toggle that an item grabbed (the toggle floats
    /// over the items); its release toggles the mode.
    // TODO: REMOVE with the debug toggle.
    debug_press: Option<ContactId>,
}
impl Widget for HomePage {
    type Builder = HomePageBuilder;

    fn build(builder: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            // A column holding the grid area, which fills the page.
            .column()
            .width(percent(100.0))
            .height(percent(100.0))
            .display(Display::Hidden);

        *s.component_mut::<Paint>(me).unwrap() = Paint::Quad(Quad::new(Color::BLACK));

        let long_press_timer = s.add_timeout(LONG_PRESS_DELAY, on_long_press_timeout);
        // input handling
        s.on::<Press>(me, on_press)
            .on::<Release>(me, on_release)
            .on::<PressMoved>(me, on_press_moved)
            .on::<PressCancelled>(me, on_press_cancelled)
            .on::<RemoveItemRequest>(me, on_remove_item)
            .on::<ResizeItemRequest>(me, on_resize_item_request)
            .on::<ItemPressed>(me, on_item_pressed)
            .on::<FitGrid>(me, on_fit_grid);

        // The grid area: the column's only child, filling the page. It
        // holds the grid on top, centred across, and the pips below.
        // Its bottom padding takes PIP_BAND off the height the grid may use.
        let grid_area = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .column()
                    .grow(1.0)
                    .flex_basis(px(0.0))
                    .min_height(px(0.0))
                    .align_items(Align::Center)
                    .padding(Insets::new(px(0.0), px(0.0), px(PIP_BAND), px(0.0))),
            ),
        );

        // The grid: the largest rectangle of its columns:rows shape the grid
        // area allows, at every scale and in either orientation, so its
        // cells are square. Width asks for the full width; the ratio
        // carries the height cap (the area's content box, so PIP_BAND stays
        // free) across to the width, so the tighter side wins and the other
        // side is left as margin. Square until FitGrid gives the real shape. Everything grid-positioned lives
        // under it, so its rect is the frame for all cell math (move_drag,
        // resize boundaries). `center()` only affects the in-flow logo;
        // absolute items ignore alignment.
        let grid = s.spawn(
            grid_area,
            div().style(
                LayoutStyle::default()
                    .width(percent(100.0))
                    .max_height(percent(100.0))
                    .aspect_ratio(GridSize::SQUARE.aspect_ratio())
                    .shrink(0.0)
                    .center(),
            ),
        );

        *s.component_mut::<NavGroup>(grid).unwrap() = NavGroup::grid();

        // The pips fill everything below the grid: the leftover height
        // plus the padding band, which the negative margin reaches into.
        let pips = s.spawn(
            grid_area,
            div().style(
                LayoutStyle::default()
                    .row()
                    .grow(1.0)
                    .flex_basis(px(0.0))
                    .margin(Insets::new(px(0.0), px(0.0), px(-PIP_BAND), px(0.0)))
                    .gap(px(PIP_GAP))
                    .center(),
            ),
        );
        let active = s.color(ColorRole::OnSurface);
        for page in 0..builder.page_count {
            let color = if page == builder.index {
                active
            } else {
                active.with_alpha(INACTIVE_PIP_ALPHA)
            };
            s.spawn(
                pips,
                div()
                    .style(
                        LayoutStyle::default()
                            .size(px(PIP_SIZE), px(PIP_SIZE))
                            .shrink(0.0),
                    )
                    .background(color)
                    .radius(PIP_SIZE / 2.0),
            );
        }

        // Spawn the background icon before items so their content draws above it.
        let logo = s
            .resource_mut::<Atlas>()
            .insert_svg(builder.svg_icon, LOGO_SIZE)
            .expect("embedded logo is a valid SVG");

        let color = s.color(ColorRole::OnSurface);
        s.spawn(grid, icon(logo).color(color));

        // The registry's entries and the icon machinery, for the tiles
        // below. The fetch guards end with the block, leaving the
        // spawner free for the loop that follows.
        let item_specs: Vec<HomeItemBuilder> = {
            let dirs = apps::host_sources().1;
            let (registry, mut atlas, mut cache) =
                s.fetch::<(Res<Registry>, ResMut<Atlas>, ResMut<IconCache>)>(me);
            if builder.debug_items {
                let mut specs = vec![
                    HomeItemBuilder::new(
                        Placement {
                            row: 0,
                            column: 1,
                            width: 2,
                            height: 1,
                        },
                        widgets::DigitalClock,
                    ),
                    HomeItemBuilder::new(
                        Placement {
                            row: 3,
                            column: 0,
                            width: 4,
                            height: 1,
                        },
                        widgets::MediaWidget,
                    ),
                    HomeItemBuilder::new(
                        Placement {
                            row: 1,
                            column: 0,
                            width: 1,
                            height: 1,
                        },
                        widgets::MonthlyCalendar,
                    ),
                    HomeItemBuilder::new(
                        Placement {
                            row: 1,
                            column: 2,
                            width: 2,
                            height: 1,
                        },
                        widgets::WordClock,
                    ),
                    HomeItemBuilder::new(
                        Placement {
                            row: 1,
                            column: 1,
                            width: 1,
                            height: 1,
                        },
                        widgets::DailyCalendar,
                    ),
                    HomeItemBuilder::new(
                        Placement {
                            row: 2,
                            column: 0,
                            width: 1,
                            height: 1,
                        },
                        widgets::Storage,
                    ),
                    HomeItemBuilder::new(
                        Placement {
                            row: 2,
                            column: 1,
                            width: 1,
                            height: 1,
                        },
                        widgets::CpuUsage,
                    ),
                    HomeItemBuilder::new(
                        Placement {
                            row: 2,
                            column: 2,
                            width: 1,
                            height: 1,
                        },
                        widgets::NetworkSpeed,
                    ),
                ];
                // Alacritty, to try a real tile where the debug controls live.
                if let Some(alacritty) = registry
                    .entries()
                    .iter()
                    .find(|e| e.id == "Alacritty.desktop")
                {
                    specs.push(app_item(
                        alacritty,
                        Placement {
                            row: 2,
                            column: 3,
                            width: 1,
                            height: 1,
                        },
                        &dirs,
                        &mut atlas,
                        &mut cache,
                    ));
                }
                specs
            } else {
                Vec::new()
            }
        };

        let placements: Vec<Placement> = item_specs.iter().map(|spec| spec.placement).collect();
        let grid_size = GridSize::SQUARE;
        let occupancy =
            grid::occupancy(grid_size, &placements).expect("valid initial item placements");
        let mut items: Vec<Handle<HomeItem>> = Vec::new();

        for spec in item_specs {
            let style = item_style(grid_size, &spec.placement);

            let item = s.spawn(grid, spec);
            // The page assigns the wrapper's percentage-based position and size.
            *s.component_mut::<LayoutStyle>(item).unwrap() = style;

            items.push(item);
        }

        // TODO: REMOVE. Debug entry into Resize mode until the gesture is decided.
        // Spawned last, so it draws above the grid and its items.
        let debug_button = builder
            .debug_items
            .then(|| spawn_debug_button(grid_area, s));

        HomePage {
            items,
            occupancy,
            grid_size,
            mode: PageMode::Normal,
            long_press: None,
            long_press_timer,
            drag: None,
            grid,
            debug_button,
            debug_press: None,
        }
    }
}

/// One app-icon item for `entry` at `placement`, its icon resolved.
fn app_item(
    entry: &DesktopApp,
    placement: Placement,
    dirs: &IconDirs,
    atlas: &mut Atlas,
    cache: &mut IconCache,
) -> HomeItemBuilder {
    let file = entry.icon.as_deref().and_then(|name| dirs.find(name));
    let icon = cache.get(atlas, file.as_ref());
    HomeItemBuilder::new(
        placement,
        widgets::AppIcon {
            entry: entry.clone(),
            icon,
        },
    )
}

/// Convert a grid footprint into a percentage-based rectangle within the page.
/// The caller supplies a valid placement. This only calculates layout; it does
/// not validate bounds, detect collisions, or update occupancy.
fn item_style(grid: GridSize, placement: &Placement) -> LayoutStyle {
    let column_percent = 100.0 / grid.columns as f32;
    let row_percent = 100.0 / grid.rows as f32;

    LayoutStyle::default()
        .absolute()
        .inset(Insets::new(
            percent(placement.row as f32 * row_percent),
            auto(),
            auto(),
            percent(placement.column as f32 * column_percent),
        ))
        .size(
            percent(placement.width as f32 * column_percent),
            percent(placement.height as f32 * row_percent),
        )
}

/// Track a possible long-press mode toggle. Presses on items while editing
/// never arrive here: the item grabs them and sends an [`ItemPressed`].
fn on_press(ctx: &mut Context<'_, HomePage>, e: &Press) {
    track_long_press(ctx, e.contact, e.position, false);
}

/// A grabbed press on an item, away from its controls. In Edit it grabs the
/// item directly; in Resize it may still become the long press that ends
/// editing. The item forwards the rest of the contact here.
fn on_item_pressed(ctx: &mut Context<'_, HomePage>, e: &ItemPressed) {
    if take_debug_press(ctx, e.contact, e.point) {
        return;
    }
    let page = ctx.me();
    if page.long_press.is_some() || page.drag.is_some() {
        return;
    }
    match page.mode {
        PageMode::Edit => {
            // Locate by handle; a stale request is a no-op.
            if let Some(index) = page.items.iter().position(|&item| item == e.item) {
                start_drag(ctx, e.contact, index, e.point, e.point);
            }
        }
        PageMode::Resize => track_long_press(ctx, e.contact, e.point, true),
        PageMode::Normal => {}
    }
}

/// Start the long-press countdown for `contact`, unless the page is
/// already busy with a press or a drag.
fn track_long_press(
    ctx: &mut Context<'_, HomePage>,
    contact: ContactId,
    position: Point,
    forwarded: bool,
) {
    let page = ctx.me();

    if page.long_press.is_some() || page.drag.is_some() {
        return;
    }

    page.long_press = Some(LongPress {
        contact,
        start_point: position,
        position,
        claimed: false,
        forwarded,
    });

    // start long press timer
    let timer = page.long_press_timer;
    ctx.start_timer(timer);

    tracing::info!("Tracking possible long press: {:?}", contact);
}

// helper function for clearing long press and associated timer
fn clear_long_press(ctx: &mut Context<'_, HomePage>, contact: ContactId) {
    let timer = {
        let page = ctx.me();
        let removed = page.long_press.take_if(|press| press.contact == contact);

        if removed.is_none() {
            return;
        }

        page.long_press_timer
    };
    ctx.cancel_timer(timer);
}

/// Finish any drag at the release position (committing its preview), then
/// clear pending long-press state.
fn on_release(ctx: &mut Context<'_, HomePage>, e: &Release) {
    if ctx.me().debug_press.take_if(|c| *c == e.contact).is_some() {
        let mode = toggled_mode(ctx.me().mode);
        set_mode(ctx, mode);
        return;
    }
    // A release can carry a newer position than the last movement event.
    move_drag(ctx, e.contact, e.position);
    finish_drag(ctx, e.contact, true);
    clear_long_press(ctx, e.contact);
}

/// Roll back any drag, then clear pending long-press state.
fn on_press_cancelled(ctx: &mut Context<'_, HomePage>, e: &PressCancelled) {
    ctx.me().debug_press.take_if(|c| *c == e.contact);
    finish_drag(ctx, e.contact, false);
    clear_long_press(ctx, e.contact);
}

/// Move an active drag. Otherwise, cancel a pending long press that moved
/// beyond the slop; a recognized (claimed) press is left alone.
fn on_press_moved(ctx: &mut Context<'_, HomePage>, e: &PressMoved) {
    if ctx.me().drag.is_some() {
        move_drag(ctx, e.contact, e.position);
        return;
    }
    let page = ctx.me();

    let Some(press) = page.long_press.as_mut() else {
        return;
    };

    if press.contact != e.contact || press.claimed {
        return;
    }

    let dx = e.position.x - press.start_point.x;
    let dy = e.position.y - press.start_point.y;
    press.position = e.position;

    // the old distance squared trick
    let distance_squared = dx * dx + dy * dy;
    if distance_squared > LONG_PRESS_SLOP * LONG_PRESS_SLOP {
        clear_long_press(ctx, e.contact);

        tracing::info!("Pending long press cancelled by movement: {:?}", e.contact);
    }
}

// helper function: change the page's mode and notify items
fn set_mode(ctx: &mut Context<'_, HomePage>, mode: PageMode) {
    let page = ctx.me();
    if page.mode == mode {
        return;
    }
    page.mode = mode;
    let targets: Vec<NodeId> = page.items.iter().map(|&item| item.id()).collect();
    tracing::info!("Switching to mode: {:?}", mode);

    // The debug button shows through both editing modes — it is the way
    // between them — and shows the mode it now toggles to. It floats over
    // the grid, so the grid keeps its size.
    if let Some(debug) = ctx.me().debug_button {
        let display = match mode {
            PageMode::Edit | PageMode::Resize => Display::Flex,
            PageMode::Normal => Display::Hidden,
        };
        let mut button = ctx.at(debug.button).unwrap();
        button.set_icon(debug.icon_for(mode));
        button.component_mut::<LayoutStyle>().unwrap().display = display;
    }

    ctx.emit(HomePageModeChanged(mode), targets);
}

/// Long-press recognition: claim the contact, toggle the mode, notify the
/// items, and — when entering Edit — start dragging the pressed item.
fn on_long_press_timeout(ctx: &mut Context<'_, HomePage>, _: &Timeout) {
    let timer = ctx.me().long_press_timer;

    // Ignore an older queued timeout if a new press restarted the countdown.
    if ctx.timer_running(timer) {
        return;
    }

    let (contact, start_point, position, forwarded) = {
        let page = ctx.me();

        let Some(press) = page.long_press.as_ref() else {
            return;
        };

        // one transition per press
        if press.claimed {
            return;
        }

        (
            press.contact,
            press.start_point,
            press.position,
            press.forwarded,
        )
    };

    // Claim the contact
    // This has to obviously happen before we change mode. A forwarded
    // press is already an item's alone, and comes to us regardless.
    if !forwarded && !ctx.claim_contact(contact) {
        return;
    }

    let mode = {
        let page = ctx.me();
        page.long_press.as_mut().unwrap().claimed = true;
        match page.mode {
            PageMode::Normal => PageMode::Edit,
            PageMode::Edit => PageMode::Normal,
            // placeholder decision. Real gesture decision comes later
            PageMode::Resize => PageMode::Normal,
        }
    };

    set_mode(ctx, mode);

    // you should be able to start dragging in the same long press
    if mode == PageMode::Edit
        && let Some(index) = item_at(ctx, start_point)
    {
        start_drag(ctx, contact, index, start_point, position);
    }
}

/// Find the item whose draggable content contains the window-local press.
/// Scan once in item order, stopping at the first match.
fn item_at(ctx: &mut Context<'_, HomePage>, point: Point) -> Option<usize> {
    let items = ctx.me().items.clone();
    items
        .iter()
        .position(|&item| ctx.at(item).unwrap().can_drag_at(point))
}

/// Called only after the page has claimed this contact.
fn start_drag(
    ctx: &mut Context<'_, HomePage>,
    contact: ContactId,
    item_index: usize,
    press: Point,
    position: Point,
) {
    let items = ctx.me().items.clone();
    let item = items[item_index];
    let rect = ctx
        .at(item)
        .unwrap()
        .component::<ComputedLayout>()
        .unwrap()
        .rect;
    let original: Vec<_> = items
        .iter()
        .map(|&item| ctx.widget::<HomeItem>(item).unwrap().placement)
        .collect();
    ctx.me().drag = Some(ItemDrag {
        contact,
        kind: DragKind::Move,
        item_index,
        grab_offset: Point::new(press.x - rect.x(), press.y - rect.y()),
        candidate: original[item_index],
        preview: Some(original.clone()),
        original,
    });
    // Long-press state has done its job. Dragging now owns the contact.
    clear_long_press(ctx, contact);
    let grid = ctx.me().grid;
    ctx.signal(RaiseItem { grid, item });
    move_drag(ctx, contact, position);
    tracing::info!("Started dragging item {item_index}");
}

/// Drive the active drag from a finger position: recompute the candidate
/// and, when it changes, refresh the preview and the styles it implies.
/// Nothing is committed here — `finish_drag` does that on release. A Move
/// wrapper follows the finger in pixels; a Resize wrapper stays at its
/// committed footprint while its frame (strips and beads) follows the
/// finger's boundary between the cell snaps.
fn move_drag(ctx: &mut Context<'_, HomePage>, contact: ContactId, position: Point) {
    let grid = ctx.me().grid;
    let rect = ctx
        .at(grid)
        .unwrap()
        .component::<ComputedLayout>()
        .unwrap()
        .rect;
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let page = ctx.me();
    let grid_size = page.grid_size;
    let Some(drag) = page.drag.as_mut().filter(|drag| drag.contact == contact) else {
        return;
    };
    let size = Size::new(rect.width(), rect.height());
    let footprint = drag.original[drag.item_index];
    // Finger position in page-local coordinates.
    let point = Point::new(position.x - rect.x(), position.y - rect.y());

    // The candidate: where the item would land if released now. A Move
    // keeps its size and rounds the nearest anchor; a Resize keeps its
    // pinned edge and rounds the dragged boundary, offset by where the
    // finger grabbed it.
    let (candidate, inset) = match drag.kind {
        DragKind::Move => {
            let width = size.width * footprint.width as f32 / grid_size.columns as f32;
            let height = size.height * footprint.height as f32 / grid_size.rows as f32;
            let left = (point.x - drag.grab_offset.x).clamp(0.0, size.width - width);
            let top = (point.y - drag.grab_offset.y).clamp(0.0, size.height - height);
            (
                grid::candidate(grid_size, footprint, left, top, size),
                // A Move wrapper follows the finger in pixels.
                Insets::new(px(top), auto(), auto(), px(left)),
            )
        }
        DragKind::Resize(edge) => {
            // The dragged boundary, following the finger's exact delta.
            let boundary = Point::new(point.x - drag.grab_offset.x, point.y - drag.grab_offset.y);
            let cell_width = size.width / grid_size.columns as f32;
            let cell_height = size.height / grid_size.rows as f32;

            let left = footprint.column as f32 * cell_width;
            let right = (footprint.column + footprint.width) as f32 * cell_width;
            let top = footprint.row as f32 * cell_height;
            let bottom = (footprint.row + footprint.height) as f32 * cell_height;

            // The live rect per axis, in page-local px: the pinned edge
            // comes from the committed footprint; the dragged edge is the
            // finger's boundary clamped to the page. It may collapse onto
            // the pinned edge, and a grow pushes past the wrapper — the
            // insets go negative, and nothing in this tree clips.
            let (x0, x1) = match edge {
                HandleEdge::Right => (left, boundary.x.clamp(left, size.width)),
                HandleEdge::Left => (boundary.x.clamp(0.0, right), right),
                _ => (left, right),
            };
            let (y0, y1) = match edge {
                HandleEdge::Bottom => (top, boundary.y.clamp(top, size.height)),
                HandleEdge::Top => (boundary.y.clamp(0.0, bottom), bottom),
                _ => (top, bottom),
            };

            // Wrapper-local insets: the frame fills [x0, x1] × [y0, y1].
            (
                grid::resize_candidate(grid_size, footprint, edge, boundary, size),
                Insets::new(px(y0 - top), px(right - x1), px(bottom - y1), px(x0 - left)),
            )
        }
    };
    let changed = candidate != drag.candidate;
    if changed {
        drag.candidate = candidate;
        // A single-edge shrink always fits: the new footprint lies inside
        // the old one, and freed cells displace nobody. Skip the search.
        drag.preview = if matches!(drag.kind, DragKind::Resize(_))
            && candidate.width * candidate.height < footprint.width * footprint.height
        {
            let mut placements = drag.original.clone();
            placements[drag.item_index] = candidate;
            Some(placements)
        } else {
            grid::rearrange(grid_size, &drag.original, drag.item_index, candidate)
        };
    }
    let index = drag.item_index;
    let item = page.items[index];
    let kind = drag.kind;

    if changed {
        // Invalid candidate? Show the original arrangement, not a stale
        // preview. The dragged wrapper is never styled mid-drag: a Move's
        // follows the finger in pixels, a Resize's stays at its committed
        // footprint while the frame previews.
        let drag = ctx.me().drag.as_ref().unwrap();
        let placements = drag.preview.as_ref().unwrap_or(&drag.original).clone();

        apply_layout(ctx, &placements, Some(index));
    }

    match kind {
        DragKind::Move => {
            ctx.at(item)
                .unwrap()
                .component_mut::<LayoutStyle>()
                .unwrap()
                .inset = inset
        }
        DragKind::Resize(_) => ctx.at(item).unwrap().set_live_frame(inset),
    }
}

/// Apply a preview to existing wrappers. Mid-drag the dragged item is
/// skipped — the finger owns its geometry (a Move's pixel insets, a
/// Resize's frame). `finish_drag` calls this with nothing skipped, which
/// also replaces the dragged wrapper's pixel insets with percentages.
fn apply_layout(ctx: &mut Context<'_, HomePage>, placements: &[Placement], skip: Option<usize>) {
    let items = ctx.me().items.clone();
    let grid_size = ctx.me().grid_size;

    // TODO: Filter these based on what actually changed in the preview
    // placement and keep the others the same? We're currently writing styles
    // for every non-dragged item whenever the candidate changes.
    for (index, (&item, placement)) in items.iter().zip(placements).enumerate() {
        if Some(index) != skip {
            *ctx.at(item)
                .unwrap()
                .component_mut::<LayoutStyle>()
                .unwrap() = item_style(grid_size, placement);
        }
    }
}

/// End the matching drag: commit its preview on release, or restore the
/// original arrangement on cancellation or an invalid drop.
fn finish_drag(ctx: &mut Context<'_, HomePage>, contact: ContactId, commit: bool) {
    let Some(drag) = ctx.me().drag.take_if(|drag| drag.contact == contact) else {
        return;
    };
    let accepted = commit && drag.preview.is_some();
    let placements = if accepted {
        drag.preview.unwrap()
    } else {
        drag.original
    };
    let items = ctx.me().items.clone();
    for (&item, &placement) in items.iter().zip(&placements) {
        ctx.widget_mut::<HomeItem>(item).unwrap().placement = placement;
    }
    let grid_size = ctx.me().grid_size;
    ctx.me().occupancy =
        grid::occupancy(grid_size, &placements).expect("drag result must be a valid grid");
    // This also replaces the dragged item's pixel offsets with percentages.
    apply_layout(ctx, &placements, None);

    // A resize's live preview ends with the drag, committed or rolled
    // back: the frame fills the wrapper again, wherever it landed. A Move
    // never moved the frame, so skip it.
    if matches!(drag.kind, DragKind::Resize(_)) {
        ctx.at(items[drag.item_index]).unwrap().clear_live_frame();
    }
    tracing::info!(
        "Finished dragging item {}: committed={accepted}",
        drag.item_index
    );
}

/// Remove the requesting item: drop it from the list and the tree, then
/// rebuild occupancy, whose indices shifted. Refused while a drag is
/// running, and a no-op for an item that is already gone.
fn on_remove_item(ctx: &mut Context<'_, HomePage>, e: &RemoveItemRequest) {
    // an on going drag relies on indicies being stable. Don't remove while a drag is on going
    // This could happen if you're dragging with one finger and use another
    // finger to hit the X button
    let page = ctx.me();
    if page.drag.is_some() {
        return;
    }

    // find handle. There could be a scheduling issue, so this might already
    // have been removed, hence the let Some()
    let Some(index) = page.items.iter().position(|&item| item == e.0) else {
        return;
    };

    ctx.me().items.remove(index);
    ctx.remove(e.0);
    tracing::info!("Removed item {index}");

    // rebuild occupancy
    let items: Vec<_> = ctx.me().items.clone();
    let placements: Vec<Placement> = items
        .iter()
        .map(|&item| ctx.widget::<HomeItem>(item).unwrap().placement)
        .collect();

    let grid_size = ctx.me().grid_size;
    ctx.me().occupancy =
        grid::occupancy(grid_size, &placements).expect("removal keeps a valid grid");
}

/// Start a resize from a pressed handle: build the drag state, fed by the
/// moves and release the item forwards. The candidate starts at the
/// item's own footprint — the handle sits on its current edge — so
/// nothing moves until the finger drags a boundary.
fn on_resize_item_request(ctx: &mut Context<'_, HomePage>, e: &ResizeItemRequest) {
    // The debug toggle floats above the handles: it wins where they meet.
    if take_debug_press(ctx, e.contact, e.point) {
        return;
    }
    let index = {
        let page = ctx.me();
        // Only Resize mode resizes: a queued request can race a mode flip
        // delivered earlier in the same flush.
        if page.mode != PageMode::Resize || page.drag.is_some() {
            return;
        }
        // Locate by handle; a stale request is a no-op.
        page.items.iter().position(|&item| item == e.item)
    };
    let Some(index) = index else {
        return;
    };
    // The item grabbed the contact and forwards it; nothing to claim.
    // Clear any pending long press on it, so its timer cannot flip modes
    // mid-resize.
    clear_long_press(ctx, e.contact);

    let grid = ctx.me().grid;
    let rect = ctx
        .at(grid)
        .unwrap()
        .component::<ComputedLayout>()
        .unwrap()
        .rect;
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let size = Size::new(rect.width(), rect.height());
    let footprint = ctx.widget::<HomeItem>(e.item).unwrap().placement;

    // The finger grabbed the handle NEAR the dragged boundary, not on it.
    // Remember that gap — the Move's grab-offset trick — so the boundary
    // stays exactly where it is until the finger actually moves it.
    let grid_size = ctx.me().grid_size;
    let cell_width = size.width / grid_size.columns as f32;
    let cell_height = size.height / grid_size.rows as f32;
    let boundary = match e.edge {
        HandleEdge::Right => Point::new(
            (footprint.column + footprint.width) as f32 * cell_width,
            0.0,
        ),
        HandleEdge::Left => Point::new(footprint.column as f32 * cell_width, 0.0),
        HandleEdge::Bottom => {
            Point::new(0.0, (footprint.row + footprint.height) as f32 * cell_height)
        }
        HandleEdge::Top => Point::new(0.0, footprint.row as f32 * cell_height),
    };
    let press = Point::new(e.point.x - rect.x(), e.point.y - rect.y());
    let grab_offset = Point::new(press.x - boundary.x, press.y - boundary.y);

    let items = ctx.me().items.clone();
    let original: Vec<Placement> = items
        .iter()
        .map(|&item| ctx.widget::<HomeItem>(item).unwrap().placement)
        .collect();
    ctx.me().drag = Some(ItemDrag {
        contact: e.contact,
        kind: DragKind::Resize(e.edge),
        item_index: index,
        grab_offset,
        candidate: footprint,
        preview: Some(original.clone()),
        original,
    });
    tracing::info!("Started resizing item {index} from edge {:?}", e.edge);
}

/// Take the grid's fitted rows and columns: reshape the grid node so its
/// cells stay square, then re-place every item in the new cell units.
/// Placements need no change: a fitted grid is never smaller than the
/// square one on either axis, so every footprint still fits where it is.
/// A drag running now (unlikely, this early) is rolled back first, since
/// its preview was computed for the old grid.
fn on_fit_grid(ctx: &mut Context<'_, HomePage>, e: &FitGrid) {
    if ctx.me().grid_size == e.0 {
        return;
    }
    if let Some(contact) = ctx.me().drag.as_ref().map(|drag| drag.contact) {
        finish_drag(ctx, contact, false);
    }
    ctx.me().grid_size = e.0;

    let grid = ctx.me().grid;
    ctx.at(grid)
        .unwrap()
        .component_mut::<LayoutStyle>()
        .unwrap()
        .aspect_ratio = Some(e.0.aspect_ratio());

    let items = ctx.me().items.clone();
    let placements: Vec<Placement> = items
        .iter()
        .map(|&item| ctx.widget::<HomeItem>(item).unwrap().placement)
        .collect();
    ctx.me().occupancy =
        grid::occupancy(e.0, &placements).expect("a fitted grid holds every placement");
    apply_layout(ctx, &placements, None);
    tracing::info!("Fitted the grid to {} × {}", e.0.columns, e.0.rows);
}

/// Tree edits require App rather than Context. Keep the same item nodes and
/// vector indices, but draw the dragged subtree last within the grid area
/// (above its neighbours).
pub(super) struct RaiseItem {
    grid: Handle<Div>,
    item: Handle<HomeItem>,
}
impl Signal for RaiseItem {}

pub(super) fn raise_item(app: &mut App, e: &RaiseItem) {
    if !app.is_live(e.grid) || !app.is_live(e.item) {
        return;
    }
    if app.children(e.grid).unwrap().last() == Some(&e.item.id()) {
        return;
    }
    // move_to(same_parent) is a no-op. A round trip through the grid's
    // parent appends the item to the grid. Both moves happen before
    // layout/rendering.
    let parent = app.parent(e.grid).unwrap();
    app.move_to(e.item, parent);
    app.move_to(e.item, e.grid);
}

// ── debug: resize-mode entry ─────────────────────────────────────────
// TODO: REMOVE. Temporary stand-in for the real resize-mode entry gesture,
// so the resize pipeline can be built and tested ahead of the gesture
// design. Only spawns on debug pages.

/// The mode a debug-button click switches to: the Edit <-> Resize pair,
/// entering Resize from anywhere else.
fn toggled_mode(current: PageMode) -> PageMode {
    match current {
        PageMode::Resize => PageMode::Edit,
        PageMode::Normal | PageMode::Edit => PageMode::Resize,
    }
}

/// The debug toggle and the two icons it switches between.
#[derive(Clone, Copy)]
struct DebugButton {
    button: Handle<Button>,
    /// Shown in Edit: a click enters Resize.
    resize_icon: SpriteId,
    /// Shown in Resize: a click goes back to Edit.
    done_icon: SpriteId,
}

impl DebugButton {
    /// The icon for the mode a click switches to from `mode`.
    fn icon_for(self, mode: PageMode) -> SpriteId {
        match toggled_mode(mode) {
            PageMode::Edit => self.done_icon,
            _ => self.resize_icon,
        }
    }
}

/// A press an item grabbed that landed on the debug toggle, which floats
/// above the items: hold it for the release, which toggles the mode.
/// `false` if the toggle is not under `point`, or is busy.
fn take_debug_press(ctx: &mut Context<'_, HomePage>, contact: ContactId, point: Point) -> bool {
    let Some(debug) = ctx.me().debug_button else {
        return false;
    };
    if ctx.me().debug_press.is_some() || ctx.me().drag.is_some() {
        return false;
    }
    let button = ctx.at(debug.button).unwrap();
    let shown = button.component::<LayoutStyle>().unwrap().display != Display::Hidden;
    let rect = button.component::<ComputedLayout>().unwrap().rect;
    if !shown || !rect.contains(point) {
        return false;
    }
    ctx.me().debug_press = Some(contact);
    true
}

/// Spawn the debug button floating over the page's bottom-right corner: a
/// round, icon-only themed button, hidden until the page enters an editing
/// mode, whose icon shows the mode a click switches to, refreshing with
/// every mode change. TODO: REMOVE with the real gesture.
fn spawn_debug_button(area: Handle<Div>, s: &mut Spawner<'_, HomePage>) -> DebugButton {
    let (resize_icon, done_icon) = {
        let mut atlas = s.resource_mut::<Atlas>();
        let mut load = |svg| {
            atlas
                .insert_svg(svg, DEBUG_ICON_SIZE)
                .expect("embedded icon is a valid SVG")
        };
        (load(assets::icons::ROTATE), load(assets::icons::BACKSPACE))
    };
    // Filled, in the primary colour like the × and the resize frame. The
    // style replaces the size's themed defaults: a fixed square that
    // centres the icon, rounded into a circle.
    let button = s.spawn(
        area,
        button()
            .variant(ButtonVariant::Filled)
            .size(ButtonSize::Large)
            .icon(resize_icon)
            .radius(Corners::all(DEBUG_BUTTON_SIZE / 2.0))
            .style(
                LayoutStyle::default()
                    .row()
                    .center()
                    .size(px(DEBUG_BUTTON_SIZE), px(DEBUG_BUTTON_SIZE)),
            ),
    );
    // Pinned to the area's bottom-right corner, over the pips' band and the
    // bottom edge of the grid's last cell.
    *s.component_mut::<LayoutStyle>(button).unwrap() = LayoutStyle::default()
        .absolute()
        .inset(Insets::new(
            auto(),
            px(DEBUG_BUTTON_MARGIN),
            px(DEBUG_BUTTON_MARGIN),
            auto(),
        ))
        .display(Display::Hidden);

    // Reached directly where no item lies beneath; over an item, the item
    // grabs the press and the page routes it here (`take_debug_press`).
    s.on::<Press>(button, |ctx, e| {
        // Claim like the ×: holding this button must never become a page
        // long-press that flips modes underneath us.
        ctx.claim_contact(e.contact);
    })
    .on::<Clicked>(button, |ctx, _| {
        // Toggle the Edit <-> Resize pair; set_mode notifies the items and
        // refreshes this button's icon.
        let mode = toggled_mode(ctx.me().mode);
        set_mode(ctx, mode);
    });

    DebugButton {
        button,
        resize_icon,
        done_icon,
    }
}

#[cfg(test)]
#[path = "../tests/unit/page.rs"]
mod tests;
