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
/// Space around the content in Edit and Resize modes, reserved for the ×
/// button and the resize beads. Normal mode uses only half of
/// [`CELL_GAP`], so widgets sit next to each other.
const EDIT_CONTENT_INSETS: f32 = 28.0;
/// Space around the content in Normal mode: half the gap on each side.
const NORMAL_CONTENT_INSETS: f32 = CELL_GAP / 2.0;
/// Edge length of a resize-handle bead, in logical pixels.
const RESIZE_HANDLE_SIZE: f32 = 24.0;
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
pub(super) struct HomeItem {
    /// Committed grid footprint. The page validates it and assigns the
    /// wrapper's rectangle from it.
    pub(super) placement: Placement,
    /// Hidden until the page's mode-change handler shows it.
    pub(super) x_button: Handle<Button>,

    /// The Resize-mode affordance: an unpainted container holding the
    /// four opaque edge strips and the four handle beads. Its display
    /// governs the whole group, so the page's mode flip shows or hides
    /// everything at once. During a live resize the page writes its
    /// inset (`set_live_frame`) and the children follow for free. At
    /// rest it fills the wrapper.
    pub(super) resize_frame: Handle<Div>,

    /// The actual widget child. `pub(super)` lets the page's tests locate
    /// the draggable content rect; production code uses
    /// [`HomeItemContext::can_drag_at`] instead of reading it directly.
    pub(super) content: Handle<Div>,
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
        // Items are built in Normal mode; the mode handler widens this.
        style.inset = Insets::all(px(content_insets(PageMode::Normal)));

        // ------- X Button ---------
        // Spawn after the card so the x button draws above its top-right
        // corner.
        let x_button = s.spawn(
            me,
            button()
                .variant(ButtonVariant::Filled)
                .size(ButtonSize::Small)
                .label("×")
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
        s.on::<Press>(x_button, |ctx, e| {
            if ctx.claim_contact(e.contact) {
                tracing::info!("(x) badge pressed: {:?}", e.contact);
            }
        })
        /*
        WARNING / TO FIX: If we ever change the way that Clicked works (only to
        mouse and not released along side Release), this will need to be fixed.
        Release, PressCancelled and PressMoved would have to be added OR
        replace all interactivity events with a single Tap
        */
        .on::<Clicked>(x_button, move |ctx, _| {
            // The grid area sits between items and the page, so walk up to
            // the owning page rather than assuming `.parent()` finds it.
            ctx.emit(RemoveItemRequest(me), owning_page(ctx));
            tracing::info!("X button clicked, removal requested for item id: {:?}", me);
        });

        // --- resize frame, the beads and the strips ---
        let resize_frame = spawn_resize_frame(me, s);

        s.on::<HomePageModeChanged>(me, on_mode_changed);

        HomeItem {
            placement: item.placement,
            x_button,
            content: home_widget,
            resize_frame,
        }
    }
}

/// How far the content sits inside the wrapper in `mode`: just half the
/// gap in Normal, room for the editing controls in Edit and Resize.
pub(super) fn content_insets(mode: PageMode) -> f32 {
    match mode {
        PageMode::Normal => NORMAL_CONTENT_INSETS,
        PageMode::Edit | PageMode::Resize => EDIT_CONTENT_INSETS,
    }
}

/// React to the page's mode: show the × in Edit, the footprint frame
/// (strips and beads together) in Resize, and hide all of it in Normal.
/// The content shrinks in the editing modes to clear room for those
/// controls, and grows back to the small Normal gap.
fn on_mode_changed(ctx: &mut Context<'_, HomeItem>, e: &HomePageModeChanged) {
    let (x_button, frame, content) = {
        let item = ctx.me();
        (item.x_button, item.resize_frame, item.content)
    };

    ctx.at(content)
        .unwrap()
        .component_mut::<LayoutStyle>()
        .unwrap()
        .inset = Insets::all(px(content_insets(e.0)));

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

/// An item's × button asked its owning page to remove it. The page owns the
/// decision and all bookkeeping: the item list, occupancy, and the tree.
pub(super) struct RemoveItemRequest(pub(super) Handle<HomeItem>);
impl Event for RemoveItemRequest {}

/// A resize handle was pressed on this item's `edge`. Like the × request,
/// the page owns what follows: it claims the contact and drives the resize.
/// `point` is the window-local press position — the bead sits NEAR its
/// boundary, not on it, so the page derives the finger's gap to that
/// boundary from it.
pub(super) struct ResizeItemRequest {
    pub(super) item: Handle<HomeItem>,
    pub(super) edge: HandleEdge,
    pub(super) contact: ContactId,
    pub(super) point: Point,
}
impl Event for ResizeItemRequest {}

/// Spawn the Resize-mode affordance under `me`: an unpainted frame
/// container holding four opaque edge strips and four handle beads.
/// Returns the frame's handle — the one node the page talks to
/// afterwards (`set_live_frame`, the mode flip's display write).
#[inline]
fn spawn_resize_frame(me: Handle<HomeItem>, s: &mut Spawner<'_, HomeItem>) -> Handle<Div> {
    // The frame is an unpainted container: no quad covers the content,
    // so it always shows through. Its display governs the whole group,
    // and during a live resize the page writes its inset — the strips
    // and beads follow for free.
    let resize_frame = s.spawn(
        me,
        div().style(
            LayoutStyle::default()
                .absolute()
                .inset(Insets::all(px(0.0)))
                .display(Display::Hidden),
        ),
    );

    let frame_colour = s.color(ColorRole::Primary);
    // Frame children, in spawn order: a strip, bead pair per edge —
    // Top, Bottom, Left, Right, matching HandleEdge's declaration
    // order. The tests find the beads by this order.
    for (edge, bead_insets, bead_margin, strip_insets, strip_horizontal) in [
        (
            HandleEdge::Top,
            Insets::new(px(0.0), px(0.0), auto(), px(0.0)),
            Insets::new(px(0.0), auto(), px(0.0), auto()),
            Insets::new(px(0.0), px(0.0), auto(), px(0.0)),
            true,
        ),
        (
            HandleEdge::Bottom,
            Insets::new(auto(), px(0.0), px(0.0), px(0.0)),
            Insets::new(px(0.0), auto(), px(0.0), auto()),
            Insets::new(auto(), px(0.0), px(0.0), px(0.0)),
            true,
        ),
        (
            HandleEdge::Left,
            Insets::new(px(0.0), auto(), px(0.0), px(0.0)),
            Insets::new(auto(), px(0.0), auto(), px(0.0)),
            Insets::new(px(0.0), auto(), px(0.0), px(0.0)),
            false,
        ),
        (
            HandleEdge::Right,
            Insets::new(px(0.0), px(0.0), px(0.0), auto()),
            Insets::new(auto(), px(0.0), auto(), px(0.0)),
            Insets::new(px(0.0), px(0.0), px(0.0), auto()),
            false,
        ),
    ] {
        // draw strips
        let (width, height) = if strip_horizontal {
            (auto(), px(RESIZE_FRAME_WIDTH))
        } else {
            (px(RESIZE_FRAME_WIDTH), auto())
        };
        let strip = s.spawn(
            resize_frame,
            div().style(
                LayoutStyle::default()
                    .absolute()
                    .inset(strip_insets)
                    .size(width, height),
            ),
        );
        *s.component_mut::<Paint>(strip).unwrap() = Paint::Quad(Quad::new(frame_colour));

        let bead = s.spawn(
            resize_frame,
            // we're using divs instead of buttons because unlike the X button,
            // we don't want to claim any presses here. We send an event and
            // let HomePage deal with the subsequent drag and resize.
            div().style(
                LayoutStyle::default()
                    .absolute()
                    .inset(bead_insets)
                    .margin(bead_margin)
                    .size(px(RESIZE_HANDLE_SIZE), px(RESIZE_HANDLE_SIZE)),
            ),
        );

        *s.component_mut::<Paint>(bead).unwrap() =
            Paint::Quad(Quad::new(frame_colour).radius(RESIZE_HANDLE_SIZE / 2.0));

        s.on::<Press>(bead, move |ctx, e| {
            tracing::info!("Resize handle {:?} pressed: {:?}", edge, e.contact);
            // No claim here — the page claims from its ResizeItemRequest
            // handler, which runs in the SAME flush as this press. Timers
            // fire only from ring events between ticks, never mid-flush,
            // and the page clears its own pending long press when it
            // claims, so no timeout can sneak in between.
            ctx.emit(
                ResizeItemRequest {
                    item: me,
                    edge,
                    contact: e.contact,
                    point: e.position,
                },
                owning_page(ctx),
            );
        });
    }
    resize_frame
}

#[cfg(test)]
#[path = "../tests/unit/items.rs"]
mod tests;
