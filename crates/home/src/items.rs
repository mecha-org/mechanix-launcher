//! Logical grid placement and the positioning wrapper for a homescreen item.

use mecha_wayland::mechanix_widgets::prelude::{Button, ButtonSize, ButtonVariant, button};
use mecha_wayland::prelude::*;

use crate::page::{HomePage, HomePageModeChanged, PageMode};

pub(crate) mod content;

/// Edge length of the × button, in logical pixels.
const X_BUTTON_SIZE: f32 = 24.0;
/// Minimum space around the square content, reserved for editing controls.
const CONTENT_INSETS: f32 = 28.0;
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

    /// Hidden until the page's mode-change handler shows it.
    /// Ordering on the handles: Top, Bottom, Left, Right
    pub(super) resize_handles: [Handle<Div>; 4],

    /// The footprint outline shown in Resize mode: four opaque edge strips
    /// in an unpainted container, so nothing ever covers the content. As a
    /// wrapper child it follows the live resize preview for free.
    pub(super) resize_frame: Handle<Div>,

    /// The actual widget child. `pub(super)` lets the page's tests locate
    /// the draggable content rect; production code uses
    /// [`HomeItem::can_drag_at`] instead of reading it directly.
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
        style.inset = Insets::all(px(CONTENT_INSETS));

        // ------ Footprint frame ---------
        // Pixel-style outline: four opaque strips around the wrapper's cell
        // footprint, inside an unpainted container. No quad ever covers the
        // content — there is no fill to blend, so the content always shows.
        // As a wrapper child, the live resize preview moves it too:
        // apply_layout rewrites the wrapper's style on every candidate
        // change, and this follows. The strips carry no handlers; only the
        // container's visibility is mode-controlled. Spawned between the
        // content and the × so the button and beads draw above it.
        let resize_frame = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .absolute()
                    .inset(Insets::all(px(0.0)))
                    .display(Display::Hidden),
            ),
        );
        let edge = s.color(ColorRole::Primary);
        // (insets, horizontal strip?) — each strip hugs two opposite edges;
        // the spanned axis derives its size from the insets, the other is
        // the stroke thickness.
        for (insets, horizontal) in [
            (Insets::new(px(0.0), px(0.0), auto(), px(0.0)), true),
            (Insets::new(auto(), px(0.0), px(0.0), px(0.0)), true),
            (Insets::new(px(0.0), auto(), px(0.0), px(0.0)), false),
            (Insets::new(px(0.0), px(0.0), px(0.0), auto()), false),
        ] {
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
                        .inset(insets)
                        .size(width, height),
                ),
            );
            *s.component_mut::<Paint>(strip).unwrap() = Paint::Quad(Quad::new(edge));
        }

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

        // ------ Handle bars ---------
        // Each bead hugs its edge (a zero inset on it) and centers along it:
        // both insets on the other axis are zero, with `auto` margins between
        // them, so taffy splits the leftover space equally per side. There is
        // no `percent(50)`: that pins the bead's *edge* at the midpoint,
        // leaving the bead half its size off center. And the centering lives
        // on the bead itself, so the page's whole-style write to the wrapper
        // (page.rs `item_style`) cannot lose it.
        let resize_handles = [
            (
                HandleEdge::Top,
                Insets::new(px(0.0), px(0.0), auto(), px(0.0)),
                Insets::new(px(0.0), auto(), px(0.0), auto()),
            ),
            (
                HandleEdge::Bottom,
                Insets::new(auto(), px(0.0), px(0.0), px(0.0)),
                Insets::new(px(0.0), auto(), px(0.0), auto()),
            ),
            (
                HandleEdge::Left,
                Insets::new(px(0.0), auto(), px(0.0), px(0.0)),
                Insets::new(auto(), px(0.0), auto(), px(0.0)),
            ),
            (
                HandleEdge::Right,
                Insets::new(px(0.0), px(0.0), px(0.0), auto()),
                Insets::new(auto(), px(0.0), auto(), px(0.0)),
            ),
        ]
        .map(|(edge, insets, margin)| {
            let bead = s.spawn(
                me,
                // we're using divs instead of buttons because unlike the X button,
                // we don't want to claim any presses here. We send an event and
                // let HomePage deal with the subsequent drag and resize.
                div().style(
                    LayoutStyle::default()
                        .absolute()
                        .inset(insets)
                        .margin(margin)
                        .size(px(RESIZE_HANDLE_SIZE), px(RESIZE_HANDLE_SIZE))
                        .display(Display::Hidden),
                ),
            );

            *s.component_mut::<Paint>(bead).unwrap() = Paint::Quad(
                Quad::new(s.color(ColorRole::Primary)).radius(RESIZE_HANDLE_SIZE / 2.0),
            );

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
            bead
        });

        s.on::<HomePageModeChanged>(me, on_mode_changed);

        // Only here to determine insets.
        // s.on::<OnChanged<ComputedLayout>>(me, on_layout_changed);
        HomeItem {
            placement: item.placement,
            x_button,
            content: home_widget,
            resize_handles,
            resize_frame,
        }
    }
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

impl HomeItem {
    /// Check whether a window-local point lies inside the content, excluding
    /// the surrounding space reserved for editing controls. Right and bottom
    /// edges are exclusive, so zero-sized content cannot match.
    pub fn can_drag_at(ctx: &mut Context<'_, Self>, point: Point) -> bool {
        let content = ctx.me().content;
        let rect = ctx
            .at(content)
            .unwrap()
            .component::<ComputedLayout>()
            .unwrap()
            .rect;

        rect.x() <= point.x
            && point.x < rect.x() + rect.width()
            && rect.y() <= point.y
            && point.y < rect.y() + rect.height()
    }
}

/// React to the page's mode: show the × in Edit, the resize handles and
/// footprint frame in Resize, and hide all of it in Normal.
fn on_mode_changed(ctx: &mut Context<'_, HomeItem>, e: &HomePageModeChanged) {
    let (x_button, handle_beads, frame) = {
        let item = ctx.me();
        (item.x_button, item.resize_handles, item.resize_frame)
    };

    let (x_display, bead_display, frame_display) = match e.0 {
        PageMode::Normal => (Display::Hidden, Display::Hidden, Display::Hidden),
        PageMode::Edit => (Display::Flex, Display::Hidden, Display::Hidden),
        PageMode::Resize => (Display::Hidden, Display::Flex, Display::Flex),
    };

    ctx.at(x_button)
        .unwrap()
        .component_mut::<LayoutStyle>()
        .unwrap()
        .display = x_display;
    for &bead in &handle_beads {
        ctx.at(bead)
            .unwrap()
            .component_mut::<LayoutStyle>()
            .unwrap()
            .display = bead_display
    }
    ctx.at(frame)
        .unwrap()
        .component_mut::<LayoutStyle>()
        .unwrap()
        .display = frame_display;
}

// TODO: Replace this handler with declarative aspect-ratio sizing when
// LayoutStyle supports fitting a square within both available dimensions.
// Fixed percentage insets alone cannot make a rectangular footprint square.
// Keep space around the content for the x button and resize handle bars.
// fn on_layout_changed(ctx: &mut Context<'_, HomeItem>, _: &OnChanged<ComputedLayout>) {
//     // This also runs when the wrapper moves or a page is hidden/shown, even on
//     // a fixed-size launcher. Desktop window resizing changes the size as well.
//     // TODO: Cache the last size per HomeItem to skip position-only changes.
//     // A global/static run-once flag would incorrectly share state across items
//     // and prevent later resizes from updating their content.
//     let (width, height) = {
//         let rect = ctx.component::<ComputedLayout>().unwrap().rect;
//         (rect.width(), rect.height())
//     };
//
//     if width <= 0.0 || height <= 0.0 {
//         return;
//     }
//
//     // the side of the inner square
//     let side = (width.min(height) - 2.0 * CONTENT_INSETS).max(0.0);
//
//     // spacing on the top/bottom and left/right
//     let horizontal = (width - side) / 2.0;
//     let vertical = (height - side) / 2.0;
//
//     let content = ctx.me().content;
//
//     ctx.at(content)
//         .unwrap()
//         .component_mut::<LayoutStyle>()
//         .unwrap()
//         .inset = Insets::new(px(vertical), px(horizontal), px(vertical), px(horizontal));
// }

#[cfg(test)]
#[path = "../tests/unit/items.rs"]
mod tests;
