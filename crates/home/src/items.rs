//! Logical grid placement and the positioning wrapper for a homescreen item.

use mecha_wayland::mechanix_widgets::prelude::{Button, ButtonSize, ButtonVariant, button};
use mecha_wayland::prelude::*;

use crate::grid::CELL_GAP;
use crate::page::{HomePage, HomePageModeChanged, PageMode};

pub(crate) mod content;
pub(crate) mod context;

// reexport
pub(crate) use context::HomeItemContext;

/// Edge length of the × button, in logical pixels.
const X_BUTTON_SIZE: f32 = 24.0;
/// Space around the content in every mode: half the gap on each side, so
/// neighbouring widgets sit [`CELL_GAP`] apart. The editing controls draw
/// on top of the content rather than reserving room of their own, so
/// entering Edit or Resize never resizes a widget.
pub(super) const CONTENT_INSETS: f32 = CELL_GAP / 2.0;
/// Length of a resize handle along its edge, in logical pixels.
const RESIZE_HANDLE_LENGTH: f32 = 28.0;
/// Thickness of a resize handle across its edge, in logical pixels.
const RESIZE_HANDLE_THICKNESS: f32 = 6.0;
/// How far past a handle's drawn rect a press still grabs it, so the
/// thin bar keeps a finger-sized target. Only the part inside the
/// wrapper counts: the wrapper is what receives the press.
const RESIZE_HANDLE_HIT_SLOP: f32 = 12.0;
/// Thickness of the Resize-mode outline strips, in logical pixels.
const RESIZE_FRAME_WIDTH: f32 = 2.0;

/// An item's footprint in grid cells, independent of the page's pixel size.
/// Coordinates are zero-based; spans must be nonzero and fit within the grid.
/// The page is responsible for validating placements before using them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Row containing the item's top edge.
    pub row: usize,
    /// Column containing the item's left edge.
    pub column: usize,

    /// Number of rows occupied.
    pub height: usize,
    /// Number of columns occupied.
    pub width: usize,
}

/// Which wrapper edge a resize handle drags.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(super) enum HandleEdge {
    Top,
    Bottom,
    Left,
    Right,
}

/// The page that owns this item: the nearest ancestor holding a `HomePage`
/// widget. Requests flow to it — HomeItem's direct parent is the grid
/// area, not the page, so `.parent()` alone no longer finds it.
fn owning_page(ctx: &Context<'_, HomeItem>) -> NodeId {
    ctx.tree()
        .ancestors(ctx.handle())
        .find(|&node| ctx.widget::<HomePage>(node).is_some())
        .expect("a HomeItem always lives under its page")
}

/// A wrapper holding an item's logical placement.
///
/// The page assigns this node's position and size. Icon/widget content is
/// spawned beneath it and manages its own internal layout. HomeItem assigns
/// that child's outer geometry and owns the editing controls.
///
/// In Edit and Resize the wrapper grabs every press over it (see
/// [`GrabPresses`]), so the widget content beneath never sees input while
/// the page is being edited. The wrapper routes each press itself: the ×
/// removes the item, a handle starts a resize, anything else goes to the
/// page as an [`ItemPressed`]. It then forwards the rest of that contact
/// (moves, release, cancellation) to the page.
pub(super) struct HomeItem {
    /// Committed grid footprint. The page validates it and assigns the
    /// wrapper's rectangle from it.
    pub(super) placement: Placement,
    /// Hidden until the page's mode-change handler shows it. Drawn only:
    /// the wrapper hit-tests it, since it never receives presses itself.
    pub(super) x_button: Handle<Button>,

    /// The Resize-mode affordance: an unpainted container holding the
    /// four opaque edge strips and the four handles. Its display
    /// governs the whole group, so the page's mode flip shows or hides
    /// everything at once. During a live resize the page writes its
    /// inset (`set_live_frame`) and the children follow for free. At
    /// rest it fills the wrapper.
    pub(super) resize_frame: Handle<Div>,
    /// The handles, in [`HandleEdge`] declaration order: Top, Bottom,
    /// Left, Right. Drawn only, like the ×.
    pub(super) handles: [Handle<Div>; 4],

    /// The actual widget child. `pub(super)` lets the page's tests locate
    /// the draggable content rect; production code uses
    /// [`HomeItemContext::can_drag_at`] instead of reading it directly.
    pub(super) content: Handle<Div>,

    /// The page's mode, as last announced. Decides which control a
    /// grabbed press can hit.
    mode: PageMode,
    /// The press this wrapper grabbed and is routing, if any.
    press: Option<GrabbedPress>,
}

/// A press the wrapper grabbed in an editing mode.
#[derive(Clone, Copy, Debug)]
struct GrabbedPress {
    contact: ContactId,
    /// `true` for a press on the ×: the release removes the item, and
    /// nothing about it reaches the page. Otherwise the page drives the
    /// contact, and the wrapper forwards its events there.
    remove: bool,
}

/// Builds one item: its committed grid placement and the widget content it
/// hosts. Removal identifies items by handle.
pub(super) struct HomeItemBuilder {
    /// Committed grid footprint within the page.
    pub(super) placement: Placement,
    /// The actual content div.
    pub(super) content: Box<dyn content::ItemContent>,
}

impl HomeItemBuilder {
    /// Boxes `content` internally so callers can pass a widget directly.
    pub(super) fn new(placement: Placement, content: impl content::ItemContent + 'static) -> Self {
        Self {
            placement,
            content: Box::new(content),
        }
    }
}

impl Build for HomeItemBuilder {
    type Widget = HomeItem;
}

impl Widget for HomeItem {
    type Builder = HomeItemBuilder;
    fn build(item: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default().absolute().center();
        *s.component_mut::<Paint>(me).unwrap() = Paint::None;

        let home_widget = item.content.spawn_item(s, me.id());
        let mut style = s.component_mut::<LayoutStyle>(home_widget).unwrap();
        style.position = Position::Absolute;
        style.inset = Insets::all(px(CONTENT_INSETS));

        // ------- X Button ---------
        // Spawn after the card so the x button draws above its top-right
        // corner. The wrapper grabs presses while editing, so the button
        // itself never gets one: `on_press` hit-tests it instead.
        let x_button = s.spawn(
            me,
            button()
                .variant(ButtonVariant::Filled)
                .size(ButtonSize::Small)
                .label("X")
                .radius(Corners::all(X_BUTTON_SIZE / 2.0))
                // inner native button fills out outer node
                .style(LayoutStyle::default().fill().center()),
        );

        // position the X button wherever we want, we also control it's
        // visibility
        *s.component_mut::<LayoutStyle>(x_button).unwrap() = LayoutStyle::default()
            .absolute()
            // TODO: maybe force this to match widgets insets ? Will need to
            // come inside OnChanged<ComputedLayout>
            .inset(Insets::new(px(0.0), px(0.0), auto(), auto()))
            .size(px(X_BUTTON_SIZE), px(X_BUTTON_SIZE))
            .display(Display::Hidden);

        // --- resize frame, the handles and the strips ---
        let (resize_frame, handles) = spawn_resize_frame(me, s);

        s.on::<HomePageModeChanged>(me, on_mode_changed)
            .on::<Press>(me, on_press)
            .on::<PressMoved>(me, on_press_moved)
            .on::<Release>(me, on_release)
            .on::<PressCancelled>(me, on_press_cancelled);

        HomeItem {
            placement: item.placement,
            x_button,
            content: home_widget,
            resize_frame,
            handles,
            mode: PageMode::Normal,
            press: None,
        }
    }
}

/// React to the page's mode: show the × in Edit, the footprint frame
/// (strips and handles together) in Resize, and hide all of it in Normal.
/// The content keeps its size throughout; the controls draw over it. In
/// both editing modes the wrapper grabs presses, keeping them from the
/// content.
fn on_mode_changed(ctx: &mut Context<'_, HomeItem>, e: &HomePageModeChanged) {
    let (x_button, frame) = {
        let item = ctx.me();
        item.mode = e.0;
        (item.x_button, item.resize_frame)
    };

    *ctx.component_mut::<GrabPresses>().unwrap() = GrabPresses(e.0 != PageMode::Normal);

    let (x_display, frame_display) = match e.0 {
        PageMode::Normal => (Display::Hidden, Display::Hidden),
        PageMode::Edit => (Display::Flex, Display::Hidden),
        PageMode::Resize => (Display::Hidden, Display::Flex),
    };

    ctx.at(x_button)
        .unwrap()
        .component_mut::<LayoutStyle>()
        .unwrap()
        .display = x_display;

    ctx.at(frame)
        .unwrap()
        .component_mut::<LayoutStyle>()
        .unwrap()
        .display = frame_display;
}

/// The computed rect of `node`, window-local.
fn rect_of<W: Widget>(ctx: &mut Context<'_, HomeItem>, node: Handle<W>) -> Rect {
    ctx.at(node)
        .unwrap()
        .component::<ComputedLayout>()
        .unwrap()
        .rect
}

/// The resize handle whose grab area holds `point`, if any: its drawn
/// rect grown by [`RESIZE_HANDLE_HIT_SLOP`] on every side.
fn handle_at(ctx: &mut Context<'_, HomeItem>, point: Point) -> Option<HandleEdge> {
    let handles = ctx.me().handles;
    let slop = Insets::all(-RESIZE_HANDLE_HIT_SLOP);
    [
        HandleEdge::Top,
        HandleEdge::Bottom,
        HandleEdge::Left,
        HandleEdge::Right,
    ]
    .into_iter()
    .zip(handles)
    .find(|&(_, handle)| rect_of(ctx, handle).inset(slop).contains(point))
    .map(|(edge, _)| edge)
}

/// A press this wrapper grabbed (it only grabs in Edit and Resize): route
/// it to the control under the finger. The × waits for the release;
/// a handle starts a resize; anything else is the page's to interpret.
fn on_press(ctx: &mut Context<'_, HomeItem>, e: &Press) {
    let (mode, x_button) = {
        let item = ctx.me();
        // In Normal the wrapper is just one node in the hit-set and the
        // press belongs to whoever claims it. One routed press at a time.
        if item.mode == PageMode::Normal || item.press.is_some() {
            return;
        }
        (item.mode, item.x_button)
    };
    let me = ctx.handle();
    let page = owning_page(ctx);

    let remove = mode == PageMode::Edit && rect_of(ctx, x_button).contains(e.position);
    ctx.me().press = Some(GrabbedPress {
        contact: e.contact,
        remove,
    });
    if remove {
        return;
    }

    let edge = (mode == PageMode::Resize)
        .then(|| handle_at(ctx, e.position))
        .flatten();
    if let Some(edge) = edge {
        tracing::info!("Resize handle {:?} pressed: {:?}", edge, e.contact);
        ctx.emit(
            ResizeItemRequest {
                item: me,
                edge,
                contact: e.contact,
                point: e.position,
            },
            page,
        );
    } else {
        ctx.emit(
            ItemPressed {
                item: me,
                contact: e.contact,
                point: e.position,
            },
            page,
        );
    }
}

/// The routed press, if `contact` is its finger and the page drives it.
fn forwarding(ctx: &mut Context<'_, HomeItem>, contact: ContactId) -> bool {
    ctx.me()
        .press
        .is_some_and(|press| press.contact == contact && !press.remove)
}

/// Forward the routed finger's movement to the page.
fn on_press_moved(ctx: &mut Context<'_, HomeItem>, e: &PressMoved) {
    if forwarding(ctx, e.contact) {
        let page = owning_page(ctx);
        ctx.emit(*e, page);
    }
}

/// End the routed press: a × press removes the item; otherwise the page
/// gets the release.
fn on_release(ctx: &mut Context<'_, HomeItem>, e: &Release) {
    let Some(press) = ctx.me().press.take_if(|press| press.contact == e.contact) else {
        return;
    };
    let page = owning_page(ctx);
    if press.remove {
        let me = ctx.handle();
        ctx.emit(RemoveItemRequest(me), page);
        tracing::info!("× tapped, removal requested for item id: {:?}", me);
    } else {
        ctx.emit(*e, page);
    }
}

/// Drop the routed press; the page hears of it unless it was on the ×.
fn on_press_cancelled(ctx: &mut Context<'_, HomeItem>, e: &PressCancelled) {
    let Some(press) = ctx.me().press.take_if(|press| press.contact == e.contact) else {
        return;
    };
    if !press.remove {
        let page = owning_page(ctx);
        ctx.emit(*e, page);
    }
}

/// An item's × button asked its owning page to remove it. The page owns the
/// decision and all bookkeeping: the item list, occupancy, and the tree.
pub(super) struct RemoveItemRequest(pub(super) Handle<HomeItem>);
impl Event for RemoveItemRequest {}

/// A resize handle was pressed on this item's `edge`. Like the × request,
/// the page owns what follows: it drives the resize, fed by the moves and
/// release the item forwards. `point` is the window-local press position
/// — the finger lands NEAR the boundary, not on it, so the page derives
/// the finger's gap to that boundary from it.
pub(super) struct ResizeItemRequest {
    pub(super) item: Handle<HomeItem>,
    pub(super) edge: HandleEdge,
    pub(super) contact: ContactId,
    pub(super) point: Point,
}
impl Event for ResizeItemRequest {}

/// A grabbed press landed on this item away from its controls. The page
/// decides what it means in its current mode (a move in Edit), fed by the
/// moves and release the item forwards. `point` is window-local.
pub(super) struct ItemPressed {
    pub(super) item: Handle<HomeItem>,
    pub(super) contact: ContactId,
    pub(super) point: Point,
}
impl Event for ItemPressed {}

/// Spawn the Resize-mode affordance under `me`: an unpainted frame
/// container holding four opaque edge strips and four handles.
/// Returns the frame's handle — the one node the page talks to
/// afterwards (`set_live_frame`, the mode flip's display write) — and
/// the handles, in [`HandleEdge`] order, for hit-testing.
#[inline]
fn spawn_resize_frame(
    me: Handle<HomeItem>,
    s: &mut Spawner<'_, HomeItem>,
) -> (Handle<Div>, [Handle<Div>; 4]) {
    // The frame is an unpainted container: no quad covers the content,
    // so it always shows through. Its display governs the whole group,
    // and during a live resize the page writes its inset — the strips
    // and handles follow for free.
    let resize_frame = s.spawn(
        me,
        div().style(
            LayoutStyle::default()
                .absolute()
                .inset(Insets::all(px(0.0)))
                .display(Display::Hidden),
        ),
    );

    // A near-white outline, so the primary colour is kept for the handles.
    let outline_colour = s.color(ColorRole::OnSurface);
    let handle_colour = s.color(ColorRole::Primary);
    let mut handles = Vec::with_capacity(4);
    // Frame children, in spawn order: a strip, handle pair per edge —
    // Top, Bottom, Left, Right, matching HandleEdge's declaration
    // order. `handles` keeps the same order.
    // Each edge: the insets that pin a strip or handle against it (the
    // far side left auto), the auto margins that centre a handle along
    // it, and whether the edge runs horizontally.
    for (edge_insets, centre_margin, horizontal) in [
        (
            Insets::new(px(0.0), px(0.0), auto(), px(0.0)),
            Insets::new(px(0.0), auto(), px(0.0), auto()),
            true,
        ),
        (
            Insets::new(auto(), px(0.0), px(0.0), px(0.0)),
            Insets::new(px(0.0), auto(), px(0.0), auto()),
            true,
        ),
        (
            Insets::new(px(0.0), auto(), px(0.0), px(0.0)),
            Insets::new(auto(), px(0.0), auto(), px(0.0)),
            false,
        ),
        (
            Insets::new(px(0.0), px(0.0), px(0.0), auto()),
            Insets::new(auto(), px(0.0), auto(), px(0.0)),
            false,
        ),
    ] {
        // The outline strip along the whole edge.
        let (width, height) = if horizontal {
            (auto(), px(RESIZE_FRAME_WIDTH))
        } else {
            (px(RESIZE_FRAME_WIDTH), auto())
        };
        let strip = s.spawn(
            resize_frame,
            div().style(
                LayoutStyle::default()
                    .absolute()
                    .inset(edge_insets)
                    .size(width, height),
            ),
        );
        *s.component_mut::<Paint>(strip).unwrap() = Paint::Quad(Quad::new(outline_colour));

        // The handle: a thicker, square-cornered bar centred on the
        // strip. Drawn only — the wrapper hit-tests it (`handle_at`) and
        // asks the page to drive the resize.
        let (width, height) = if horizontal {
            (RESIZE_HANDLE_LENGTH, RESIZE_HANDLE_THICKNESS)
        } else {
            (RESIZE_HANDLE_THICKNESS, RESIZE_HANDLE_LENGTH)
        };
        let handle = s.spawn(
            resize_frame,
            div().style(
                LayoutStyle::default()
                    .absolute()
                    .inset(edge_insets)
                    .margin(centre_margin)
                    .size(px(width), px(height)),
            ),
        );
        *s.component_mut::<Paint>(handle).unwrap() = Paint::Quad(Quad::new(handle_colour));
        handles.push(handle);
    }
    let handles = handles.try_into().expect("one handle per edge, four edges");
    (resize_frame, handles)
}

#[cfg(test)]
#[path = "../tests/unit/items.rs"]
mod tests;
