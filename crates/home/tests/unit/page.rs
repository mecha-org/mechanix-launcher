//! Page occupancy, gesture routing, and live layout previews.
//! Included under `page` so these tests can inspect its private bookkeeping.

use super::*;
use crate::HomeScreen;
use crate::widgets::PlaceholderWidget;
use mecha_wayland::mechanix_widgets::prelude::FontBook;
use screen::Screen;

#[test]
fn initial_occupancy_matches_each_pages_spawned_items() {
    let mut app = App::new();
    app.add_module(LayoutModule)
        .add_module(PaintModule)
        .add_module(WindowModule)
        .add_module(InteractivityModule)
        .add_module(MechanixTheme::dark())
        .add_module(apps::RegistryModule {
            data_dirs: Vec::new(),
        })
        .register_component::<NavGroup>()
        .init_resource::<Timers>()
        .insert_resource(Atlas::new());
    let font = app
        .resource_mut::<Atlas>()
        .add_font(assets::fonts::GEIST_MONO)
        .unwrap();
    app.insert_resource(FontBook::new(font));

    let root = app.root();
    let window = app
        .spawn(
            root,
            window().layout(LayoutStyle::default().size(px(480.0), px(800.0))),
        )
        .id();
    let home = HomeScreen.build(&mut app, window);
    // The first layout fits the grid; the second lays out its new shape.
    app.tick();
    app.tick();

    // The 480 × 776 grid area (800 less the pips' band) fits four columns
    // of 120 and six whole rows of them.
    let fitted = GridSize {
        rows: 6,
        columns: 4,
    };

    let pages = app.widget::<crate::Carousel>(home).unwrap().pages.clone();
    for page_id in pages {
        let page = app.widget::<HomePage>(page_id).unwrap();
        assert_eq!(page.grid_size, fitted, "page {page_id:?}");

        // Items live under the grid area, in spawn order, and the page
        // tracks exactly those.
        let children = app.children(page.grid).unwrap();
        let spawned_items: Vec<_> = children
            .iter()
            .copied()
            .filter(|&id| app.widget::<HomeItem>(id).is_some())
            .collect();
        let tracked_items: Vec<_> = page.items.iter().map(|item| item.id()).collect();
        assert_eq!(
            spawned_items, tracked_items,
            "track each item in spawn order"
        );
        // Only the debug page carries items.
        assert_eq!(page.debug_button.is_some(), !page.items.is_empty());

        // The occupancy table is exactly the items' footprints: every item
        // fits the fitted grid, none overlap, and every other cell is empty.
        let placements: Vec<Placement> = page
            .items
            .iter()
            .map(|&item| app.widget::<HomeItem>(item).unwrap().placement)
            .collect();
        assert_eq!(
            page.occupancy,
            grid::occupancy(page.grid_size, &placements).expect("valid initial placements"),
            "page {page_id:?}"
        );

        // The grid is the largest 4:6 rectangle on the page: on this tall
        // page, full width and flush with the top, its cells square,
        // leaving the rest to the pips.
        let page_rect = app.component::<ComputedLayout>(page_id).unwrap().rect;
        assert_eq!(
            app.component::<ComputedLayout>(page.grid).unwrap().rect,
            Rect::new(
                page_rect.x(),
                page_rect.y(),
                page_rect.width(),
                page_rect.width() * 6.0 / 4.0
            ),
        );
    }
}

/// The items `Ui` lays out on its page, in place of the debug page's
/// demonstration widgets, so these tests do not change whenever a widget
/// is added there: (row, column, width, height). Item 0 is a 2 × 1 at the
/// top, item 1 a full-width row three rows down, the rest fill around them.
const FIXTURE: [(usize, usize, usize, usize); 5] = [
    (0, 1, 2, 1),
    (3, 0, 4, 1),
    (0, 3, 1, 1),
    (1, 0, 1, 1),
    (1, 2, 2, 1),
];

/// Full input routing, with a page offset from the window origin. Timers are
/// completed synthetically so these tests need neither sleeping nor io_uring.
struct Ui {
    app: App,
    window: NodeId,
    home: NodeId,
    page: NodeId,
}

struct ExpireTimer(TimerId);
impl Event for ExpireTimer {}

struct TestClock(NodeId);
impl Build for TestClock {
    type Widget = Self;
}
impl Widget for TestClock {
    type Builder = Self;
    fn build(b: Self, _: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        s.on::<ExpireTimer>(b.0, |ctx, e| {
            // Match a one-shot expiry: stop countdown before delivering Timeout.
            ctx.cancel_timer(e.0);
            ctx.emit(Timeout { id: e.0 }, ctx.target());
        });
        b
    }
}

impl Ui {
    fn new() -> Self {
        let mut app = App::new();
        app.add_module(LayoutModule)
            .add_module(PaintModule)
            .add_module(WindowModule)
            .add_module(InteractivityModule)
            .add_module(MechanixTheme::dark())
            .add_module(apps::RegistryModule {
                data_dirs: Vec::new(),
            })
            .register_component::<NavGroup>()
            .init_resource::<Timers>()
            .insert_resource(Atlas::new());
        let font = app
            .resource_mut::<Atlas>()
            .add_font(assets::fonts::GEIST_MONO)
            .unwrap();
        app.insert_resource(FontBook::new(font));
        let root = app.root();
        let window = app
            .spawn(
                root,
                window().layout(LayoutStyle::default().size(px(560.0), px(920.0))),
            )
            .id();
        let home = HomeScreen.build(&mut app, window);
        *app.component_mut::<LayoutStyle>(home).unwrap() = LayoutStyle::default()
            .absolute()
            .inset(Insets::new(px(60.0), auto(), auto(), px(40.0)))
            // 840 high less the pips' band: four columns of 120 and six
            // whole rows, with 96 to spare for the pips. The editing
            // modes keep the same grid.
            .size(px(480.0), px(840.0));
        // Exercise dragging on the debug page, with real Home input routing:
        // it is the first page, which Home shows initially.
        let page = app.widget::<crate::Carousel>(home).unwrap().pages[0].id();
        app.spawn(root, TestClock(page));
        // Fit the grid before laying out the fixture in it.
        app.tick();
        app.tick();
        let mut ui = Self {
            app,
            window,
            home,
            page,
        };
        // Swap the debug widgets for the fixture's placeholders.
        for item in std::mem::take(&mut ui.app.widget_mut::<HomePage>(page).unwrap().items) {
            ui.app.remove(item);
        }
        for (row, column, width, height) in FIXTURE {
            ui.add_icon(Placement {
                row,
                column,
                width,
                height,
            });
        }
        // One tick lays the wrappers out; only then do the items' layout
        // handlers write their content insets, which a second tick applies.
        ui.app.tick();
        ui.app.tick();
        ui
    }

    fn page(&self) -> &HomePage {
        self.app.widget::<HomePage>(self.page).unwrap()
    }

    fn input(&mut self, finger: u32, phase: ContactPhase, x: f32, y: f32) {
        self.app.signal(ContactInput {
            window: self.window,
            contact: ContactId::Touch(finger),
            phase,
            position: Point::new(x + 40.0, y + 60.0),
            time: 0,
        });
        self.app.tick();
    }

    fn press(&mut self, x: f32, y: f32) {
        self.input(0, ContactPhase::Moved, x, y);
        self.input(0, ContactPhase::Pressed, x, y);
    }

    fn timeout(&mut self) {
        let id = self.page().long_press_timer;
        self.app.emit(ExpireTimer(id), self.page);
        self.app.tick();
    }

    fn placements(&self) -> Vec<Placement> {
        self.page()
            .items
            .iter()
            .map(|&item| self.app.widget::<HomeItem>(item).unwrap().placement)
            .collect()
    }

    fn rect(&self, index: usize) -> Rect {
        self.app
            .component::<ComputedLayout>(self.page().items[index])
            .unwrap()
            .rect
    }

    /// Window-local centre of a node's rect, converted to the page-local
    /// coordinates `input` expects: `input` adds the (40, 60) page origin
    /// back on when signalling.
    fn center_of(&self, node: impl Into<NodeId>) -> (f32, f32) {
        let rect = self.app.component::<ComputedLayout>(node).unwrap().rect;
        (
            rect.x() + rect.width() / 2.0 - 40.0,
            rect.y() + rect.height() / 2.0 - 60.0,
        )
    }

    /// Page-local centre of an item's draggable content square: a press
    /// here starts a drag on that item.
    fn content_center(&self, index: usize) -> (f32, f32) {
        let content = self
            .app
            .widget::<HomeItem>(self.page().items[index])
            .unwrap()
            .content;
        self.center_of(content)
    }

    /// Page-local centre of an item's × button; laid out only in Edit mode.
    fn x_button_center(&self, index: usize) -> (f32, f32) {
        let button = self
            .app
            .widget::<HomeItem>(self.page().items[index])
            .unwrap()
            .x_button;
        self.center_of(button)
    }

    /// Synthesize a click on the debug mode toggle.
    fn click_debug_button(&mut self) {
        let button = self
            .page()
            .debug_button
            .expect("the debug page has one")
            .button;
        self.app.emit(
            Clicked {
                contact: Some(ContactId::Touch(0)),
                position: Point::new(456.0, 110.0),
            },
            button,
        );
        self.app.tick();
    }

    /// The debug toggle's current display: up through both editing modes,
    /// hidden only in Normal.
    fn assert_debug_button(&self, display: Display) {
        let button = self
            .page()
            .debug_button
            .expect("the debug page has one")
            .button;
        assert_eq!(
            self.app.component::<LayoutStyle>(button).unwrap().display,
            display
        );
    }

    /// Switch the page's mode as `set_mode` does for the items — they
    /// grab presses and show their controls — without a long press.
    fn set_mode(&mut self, mode: PageMode) {
        self.app.widget_mut::<HomePage>(self.page).unwrap().mode = mode;
        let items: Vec<NodeId> = self.page().items.iter().map(|item| item.id()).collect();
        self.app.emit(HomePageModeChanged(mode), items);
        self.app.tick();
        self.app.tick();
    }

    /// Every item's Resize-mode footprint frame, shown only in Resize.
    fn assert_frames(&self, display: Display) {
        for &item in &self.page().items {
            let frame = self.app.widget::<HomeItem>(item).unwrap().resize_frame;
            assert_eq!(
                self.app.component::<LayoutStyle>(frame).unwrap().display,
                display,
                "item {:?}",
                item
            );
        }
    }

    /// The debug button's icon, as painted: which of its two icons it
    /// shows, for comparing against the icon in another mode.
    fn debug_button_icon(&self) -> Paint {
        let button = self
            .page()
            .debug_button
            .expect("the debug page has one")
            .button;
        let icon = self
            .app
            .widget::<Button>(button)
            .unwrap()
            .icon()
            .expect("the debug button has an icon");
        self.app.component::<Paint>(icon).unwrap().clone()
    }

    /// Page-local press point for the handle on item `index`'s `edge`:
    /// the centre of its drawn bar. Self-checking — a press here only
    /// starts a resize if the item's hit-test finds the handle there.
    fn bead_center(&self, index: usize, edge: HandleEdge) -> (f32, f32) {
        let rect = self.bead_rect(index, edge);
        (
            rect.x() + rect.width() / 2.0 - 40.0,
            rect.y() + rect.height() / 2.0 - 60.0,
        )
    }

    /// The Resize-mode frame of item `index`, laid out like `rect`: it
    /// fills the wrapper at rest, and during a resize drag it previews
    /// the live boundary between the cell snaps.
    fn frame_rect(&self, index: usize) -> Rect {
        let frame = self
            .app
            .widget::<HomeItem>(self.page().items[index])
            .unwrap()
            .resize_frame;
        self.app.component::<ComputedLayout>(frame).unwrap().rect
    }

    /// The handle's rect on item `index`'s `edge`; the item keeps its
    /// handles in HandleEdge order.
    fn bead_rect(&self, index: usize, edge: HandleEdge) -> Rect {
        let handle = self
            .app
            .widget::<HomeItem>(self.page().items[index])
            .unwrap()
            .handles[edge as usize];
        self.app.component::<ComputedLayout>(handle).unwrap().rect
    }

    /// Spawn a debug icon at `placement`, register it with the page, and
    /// settle its layout. Returns its index in `items`.
    fn add_icon(&mut self, placement: Placement) -> usize {
        let number = self.page().items.len() + 1;
        let grid = self.page().grid;
        let item = self.app.spawn(
            grid,
            HomeItemBuilder::new(
                placement,
                PlaceholderWidget {
                    label: number.to_string(),
                },
            ),
        );
        *self.app.component_mut::<LayoutStyle>(item).unwrap() =
            item_style(self.page().grid_size, &placement);
        self.app
            .widget_mut::<HomePage>(self.page)
            .unwrap()
            .items
            .push(item);
        let index = self.page().items.len() - 1;
        let original = self.placements();
        self.app
            .widget_mut::<HomePage>(self.page)
            .unwrap()
            .occupancy = grid::occupancy(self.page().grid_size, &original).unwrap();
        self.app.tick();
        index
    }

    fn assert_badges(&self, display: Display) {
        for &item in &self.page().items {
            let badge = self.app.widget::<HomeItem>(item).unwrap().x_button;
            assert_eq!(
                self.app.component::<LayoutStyle>(badge).unwrap().display,
                display
            );
        }
    }

    fn assert_grid_layout(&self, placements: &[Placement]) {
        assert_eq!(self.placements(), placements);
        assert_eq!(
            self.page().occupancy,
            grid::occupancy(self.page().grid_size, placements).unwrap()
        );
        // Geometry follows the grid's rect, the same in every mode.
        let grid = self
            .app
            .component::<ComputedLayout>(self.page().grid)
            .unwrap()
            .rect;
        for (index, placement) in placements.iter().enumerate() {
            assert_eq!(
                *self
                    .app
                    .component::<LayoutStyle>(self.page().items[index])
                    .unwrap(),
                item_style(self.page().grid_size, placement),
            );
            let rect = self.rect(index);
            assert_eq!(
                rect.x(),
                grid.x()
                    + placement.column as f32
                        * (grid.width() / self.page().grid_size.columns as f32)
            );
            assert_eq!(
                rect.y(),
                grid.y()
                    + placement.row as f32 * (grid.height() / self.page().grid_size.rows as f32)
            );
        }
    }
}

#[test]
fn long_press_starts_drag_without_lifting_and_live_preview_commits_on_release() {
    let mut ui = Ui::new();
    let original = ui.placements();
    let occupancy = ui.page().occupancy.clone();
    let item = ui.page().items[0];
    ui.assert_badges(Display::Hidden);
    let press = ui.content_center(0);
    ui.press(press.0, press.1);
    // Exactly five pixels of slop: the press still counts as a long press.
    ui.input(0, ContactPhase::Moved, press.0 + 3.0, press.1 + 4.0);
    ui.timeout();
    assert_eq!(ui.page().mode, PageMode::Edit);
    ui.assert_badges(Display::Flex);
    // The debug toggle appears with Edit mode, even mid-hold-drag.
    ui.assert_debug_button(Display::Flex);
    assert!(ui.page().long_press.is_none());
    assert!(ui.page().drag.is_some());
    assert!(
        ui.app
            .widget::<crate::Carousel>(ui.home)
            .unwrap()
            .drag
            .is_none()
    );
    assert_eq!(
        ui.app.children(ui.page().grid).unwrap().last(),
        Some(&item.id())
    );
    // Entering Edit leaves the grid where it was: the wrapper just
    // follows the finger's (3, 4) pixel offset.
    assert_eq!((ui.rect(0).x(), ui.rect(0).y()), (163.0, 64.0));

    // Drag 120 right, clamped to the grid's right edge, and 360 down: the
    // (2, 3) candidate, which lands on the row-3 neighbour and displaces
    // it one row up.
    ui.input(0, ContactPhase::Moved, press.0 + 120.0, press.1 + 360.0);
    let preview = ui.page().drag.as_ref().unwrap().preview.clone().unwrap();
    assert_eq!((preview[0].column, preview[0].row), (2, 3));
    assert_eq!((preview[1].column, preview[1].row), (0, 2));
    assert_eq!((ui.rect(0).x(), ui.rect(0).y()), (280.0, 420.0));
    // The neighbour has visibly moved BEFORE release.
    assert_eq!((ui.rect(1).x(), ui.rect(1).y()), (40.0, 300.0));
    assert_eq!(ui.placements(), original);
    assert_eq!(ui.page().occupancy, occupancy);

    ui.input(0, ContactPhase::Released, press.0 + 120.0, press.1 + 360.0);
    assert!(ui.page().drag.is_none());
    assert_eq!(ui.page().mode, PageMode::Edit);
    ui.assert_grid_layout(&preview);
    assert_eq!(
        ui.app
            .widget::<crate::Carousel>(ui.home)
            .unwrap()
            .active_page,
        0
    );
}

#[test]
fn edit_mode_grabs_immediately_and_cancel_restores_neighbours_and_dragged_item() {
    let mut ui = Ui::new();
    ui.set_mode(PageMode::Edit);
    let original = ui.placements();
    let press = ui.content_center(0);
    ui.press(press.0, press.1);
    assert!(ui.page().drag.is_some());
    assert!(
        !ui.app
            .resource::<Timers>()
            .is_running(ui.page().long_press_timer)
    );
    let neighbour_y = ui.rect(1).y();
    // Dragging three rows down lands on the row-3 neighbour and displaces it.
    ui.input(0, ContactPhase::Moved, press.0 + 120.0, press.1 + 360.0);
    assert_ne!(ui.rect(1).y(), neighbour_y);

    // An unrelated release/cancellation must not finish the drag.
    ui.app.emit(
        Release {
            contact: ContactId::Touch(1),
            position: Point::new(0.0, 0.0),
            time: 0,
        },
        ui.page,
    );
    ui.app.emit(
        PressCancelled {
            contact: ContactId::Touch(1),
            position: Point::new(0.0, 0.0),
        },
        ui.page,
    );
    ui.app.tick();
    assert!(ui.page().drag.is_some());
    ui.input(0, ContactPhase::Cancelled, press.0 + 120.0, press.1 + 360.0);
    assert!(ui.page().drag.is_none());
    assert_eq!(ui.page().mode, PageMode::Edit);
    ui.assert_grid_layout(&original);
}

#[test]
fn movement_within_one_candidate_still_follows_finger_and_return_restores_preview() {
    let mut ui = Ui::new();
    ui.set_mode(PageMode::Edit);
    let original = ui.placements();
    let press = ui.content_center(0);
    ui.press(press.0, press.1);
    let neighbour_y = ui.rect(1).y();
    // Two finger positions inside the same candidate cell, which lands on the
    // row-3 neighbour.
    ui.input(0, ContactPhase::Moved, press.0 + 110.0, press.1 + 330.0);
    let preview = ui.page().drag.as_ref().unwrap().preview.clone();
    ui.input(0, ContactPhase::Moved, press.0 + 130.0, press.1 + 380.0);
    assert_eq!(ui.page().drag.as_ref().unwrap().preview, preview);
    // The wrapper follows the finger 380 down the grid, clamped across to
    // the right edge.
    assert_eq!((ui.rect(0).x(), ui.rect(0).y()), (280.0, 440.0));
    // Returning to the grab point restores the original preview.
    ui.input(0, ContactPhase::Moved, press.0, press.1);
    assert_eq!(
        ui.page().drag.as_ref().unwrap().preview.as_ref().unwrap(),
        &original
    );
    assert_eq!(ui.rect(1).y(), neighbour_y);
    ui.input(0, ContactPhase::Released, press.0, press.1);
    ui.assert_grid_layout(&original);
}

#[test]
fn release_uses_its_final_position_and_clamps_whole_footprint() {
    let mut ui = Ui::new();
    ui.set_mode(PageMode::Edit);
    let press = ui.content_center(0);
    ui.press(press.0, press.1);
    ui.input(0, ContactPhase::Released, 2000.0, 2000.0);
    let placements = ui.placements();
    // The whole footprint stays inside: the bottom-right corner anchor
    // for item 0's span.
    assert_eq!(
        (placements[0].row, placements[0].column),
        (
            ui.page().grid_size.rows - placements[0].height,
            ui.page().grid_size.columns - placements[0].width
        )
    );
    ui.assert_grid_layout(&placements);
}

#[test]
fn invalid_drop_rolls_back_a_packed_grid() {
    let mut ui = Ui::new();
    // Fill every remaining cell with icons. Moving an icon into item 0
    // leaves no contiguous destination for that widget.
    for row in 0..ui.page().grid_size.rows {
        for column in 0..ui.page().grid_size.columns {
            if ui.page().occupancy[row][column].is_some() {
                continue;
            }
            let placement = Placement {
                row,
                column,
                width: 1,
                height: 1,
            };
            let number = ui.page().items.len() + 1;
            let grid = ui.page().grid;
            let item = ui.app.spawn(
                grid,
                HomeItemBuilder::new(
                    placement,
                    PlaceholderWidget {
                        label: number.to_string(),
                    },
                ),
            );
            *ui.app.component_mut::<LayoutStyle>(item).unwrap() =
                item_style(ui.page().grid_size, &placement);
            ui.app
                .widget_mut::<HomePage>(ui.page)
                .unwrap()
                .items
                .push(item);
        }
    }
    let original = ui.placements();
    ui.app.widget_mut::<HomePage>(ui.page).unwrap().occupancy =
        grid::occupancy(ui.page().grid_size, &original).unwrap();
    ui.app.tick();
    // After the icons exist, so they hear of the mode change too.
    ui.set_mode(PageMode::Edit);
    // The icon in row 1, directly under item 0's left column.
    let icon = 6;
    assert_eq!(original[icon].row, 1);
    assert_eq!(original[icon].column, 1);
    let press = ui.content_center(icon);
    ui.press(press.0, press.1);
    // One cell left: a valid swap with the icon there.
    ui.input(0, ContactPhase::Moved, press.0 - 120.0, press.1);
    assert!(ui.page().drag.as_ref().unwrap().preview.is_some());
    // Up into item 0: no contiguous 2x1 home exists for it.
    ui.input(0, ContactPhase::Moved, press.0, press.1 - 200.0);
    assert!(ui.page().drag.as_ref().unwrap().preview.is_none());
    // The wrapper follows the finger up, clamped to the grid's top.
    assert_eq!((ui.rect(icon).x(), ui.rect(icon).y()), (160.0, 60.0));
    for (index, placement) in original.iter().enumerate() {
        if index != icon {
            assert_eq!(
                *ui.app
                    .component::<LayoutStyle>(ui.page().items[index])
                    .unwrap(),
                item_style(ui.page().grid_size, placement),
            );
        }
    }
    ui.input(0, ContactPhase::Released, press.0, press.1 - 200.0);
    ui.assert_grid_layout(&original);
}

#[test]
fn empty_space_long_press_toggles_mode_without_dragging() {
    let mut ui = Ui::new();
    ui.assert_badges(Display::Hidden);
    for expected in [PageMode::Edit, PageMode::Normal] {
        ui.press(60.0, 100.0);
        ui.timeout();
        assert_eq!(ui.page().mode, expected);
        ui.assert_badges(if expected == PageMode::Edit {
            Display::Flex
        } else {
            Display::Hidden
        });
        ui.assert_debug_button(if expected == PageMode::Edit {
            Display::Flex
        } else {
            Display::Hidden
        });
        assert!(ui.page().drag.is_none());
        // Even a duplicate timeout may only toggle once.
        ui.timeout();
        assert_eq!(ui.page().mode, expected);
        ui.input(0, ContactPhase::Released, 60.0, 100.0);
    }
}

#[test]
fn release_cancellation_and_excess_slop_invalidate_pending_long_press() {
    for phase in [
        ContactPhase::Released,
        ContactPhase::Cancelled,
        ContactPhase::Moved,
    ] {
        let mut ui = Ui::new();
        ui.press(30.0, 40.0);
        ui.input(0, phase, 36.0, 40.0);
        assert!(ui.page().long_press.is_none());
        assert!(
            !ui.app
                .resource::<Timers>()
                .is_running(ui.page().long_press_timer)
        );
        ui.timeout();
        assert_eq!(ui.page().mode, PageMode::Normal);
        assert!(ui.page().drag.is_none());
    }
}

#[test]
fn stale_timeout_during_restarted_countdown_is_ignored() {
    let mut ui = Ui::new();
    let press = ui.content_center(0);
    ui.press(press.0, press.1);
    ui.input(0, ContactPhase::Released, press.0, press.1);
    ui.press(press.0, press.1);
    let id = ui.page().long_press_timer;
    ui.app.emit(Timeout { id }, ui.page);
    ui.app.tick();
    assert_eq!(ui.page().mode, PageMode::Normal);
    assert!(!ui.page().long_press.as_ref().unwrap().claimed);
    ui.timeout();
    assert_eq!(ui.page().mode, PageMode::Edit);
    assert!(ui.page().drag.is_some());
}

#[test]
fn debug_button_starts_hidden_and_floats_above_the_grid() {
    let ui = Ui::new();
    ui.assert_debug_button(Display::Hidden);
    // The debug button lives in the grid area, after the grid and the
    // pips, so it draws above both.
    let button = ui
        .page()
        .debug_button
        .expect("the debug page has one")
        .button;
    let area = ui.app.parent(ui.page().grid).unwrap();
    assert_eq!(ui.app.children(area).unwrap().last(), Some(&button.id()));
}

#[test]
fn debug_button_toggles_resize_mode_and_hides_x_buttons() {
    let mut ui = Ui::new();
    ui.assert_badges(Display::Hidden);
    ui.assert_debug_button(Display::Hidden);
    ui.assert_frames(Display::Hidden);
    let resize_icon = ui.debug_button_icon();

    // Enter Resize via the debug button: the × stays hidden, the button
    // stays up, and now offers the way back to Edit.
    ui.click_debug_button();
    assert_eq!(ui.page().mode, PageMode::Resize);
    ui.assert_badges(Display::Hidden);
    ui.assert_debug_button(Display::Flex);
    ui.assert_frames(Display::Flex);
    let done_icon = ui.debug_button_icon();
    assert_ne!(done_icon, resize_icon);

    // The placeholder exit: a long press returns the page to Normal, and
    // the button again offers Resize.
    ui.press(60.0, 100.0);
    ui.timeout();
    assert_eq!(ui.page().mode, PageMode::Normal);
    ui.assert_debug_button(Display::Hidden);
    ui.assert_frames(Display::Hidden);
    assert_eq!(ui.debug_button_icon(), resize_icon);

    // Both editing modes keep the button: click enters Resize, click
    // again returns to Edit — where the × buttons join it.
    ui.click_debug_button();
    assert_eq!(ui.page().mode, PageMode::Resize);
    ui.assert_debug_button(Display::Flex);
    ui.assert_frames(Display::Flex);
    ui.click_debug_button();
    assert_eq!(ui.page().mode, PageMode::Edit);
    ui.assert_debug_button(Display::Flex);
    ui.assert_badges(Display::Flex);
    assert_eq!(ui.debug_button_icon(), resize_icon);
}

#[test]
fn debug_button_over_an_item_still_toggles_the_mode() {
    let mut ui = Ui::new();
    ui.press(60.0, 100.0);
    ui.timeout();
    ui.input(0, ContactPhase::Released, 60.0, 100.0);
    assert_eq!(ui.page().mode, PageMode::Edit);

    // Float the button over item 0's lower right, clear of its ×.
    let button = ui.page().debug_button.unwrap().button;
    ui.app.component_mut::<LayoutStyle>(button).unwrap().inset =
        Insets::new(px(70.0), auto(), auto(), px(300.0));
    ui.app.tick();
    let (x, y) = ui.center_of(button);
    let item = ui.rect(0);
    assert!(item.contains(Point::new(x + 40.0, y + 60.0)));

    // Edit: the item grabs the press, but the page hands it to the button
    // instead of dragging the item.
    ui.press(x, y);
    assert!(ui.page().drag.is_none());
    ui.input(0, ContactPhase::Released, x, y);
    assert_eq!(ui.page().mode, PageMode::Resize);

    // Resize: the button wins over the item's handles too.
    let original = ui.placements();
    ui.press(x, y);
    assert!(ui.page().drag.is_none());
    ui.input(0, ContactPhase::Released, x, y);
    assert_eq!(ui.page().mode, PageMode::Edit);
    assert_eq!(ui.placements(), original);
}

#[test]
fn x_button_click_removes_the_item_and_rebuilds_occupancy() {
    let mut ui = Ui::new();
    // Enter Edit mode so the × buttons are shown and laid out.
    ui.press(60.0, 100.0);
    ui.timeout();
    assert_eq!(ui.page().mode, PageMode::Edit);
    ui.input(0, ContactPhase::Released, 60.0, 100.0);

    let before = ui.page().items.len();
    let removed = ui.page().items[0];
    // The survivors keep their placements; their occupancy indices shift down.
    let survivors: Vec<Placement> = ui.placements().iter().skip(1).cloned().collect();

    // The item grabs the press and finds the × under it: no drag starts,
    // no mode toggle, no page swipe.
    let (x, y) = ui.x_button_center(0);
    ui.press(x, y);
    ui.input(0, ContactPhase::Released, x, y);

    assert!(!ui.app.is_live(removed));
    let page = ui.page();
    assert_eq!(page.items.len(), before - 1);
    assert_eq!(ui.placements(), survivors);
    assert_eq!(
        page.occupancy,
        grid::occupancy(page.grid_size, &survivors).unwrap()
    );
    assert_eq!(page.mode, PageMode::Edit);
    assert!(page.drag.is_none());
}

#[test]
fn removal_request_during_a_drag_is_refused() {
    let mut ui = Ui::new();
    // Enter Edit mode so the × buttons are shown and laid out.
    ui.press(60.0, 100.0);
    ui.timeout();
    ui.input(0, ContactPhase::Released, 60.0, 100.0);
    let before = ui.page().items.len();

    // Finger 0 drags item 0...
    let press = ui.content_center(0);
    ui.press(press.0, press.1);
    assert!(ui.page().drag.is_some());

    // ...while finger 1 clicks item 0's ×.
    let (x, y) = ui.x_button_center(0);
    ui.input(1, ContactPhase::Moved, x, y);
    ui.input(1, ContactPhase::Pressed, x, y);
    ui.input(1, ContactPhase::Released, x, y);

    // The request was refused: the drag and all items survive.
    assert!(ui.page().drag.is_some());
    assert_eq!(ui.page().items.len(), before);
    let original = ui.placements();
    assert_eq!(
        ui.page().occupancy,
        grid::occupancy(ui.page().grid_size, &original).unwrap()
    );

    // Ending the drag afterwards still commits cleanly.
    ui.input(0, ContactPhase::Released, press.0, press.1);
    assert!(ui.page().drag.is_none());
    ui.assert_grid_layout(&original);
}

#[test]
fn right_handle_grow_snaps_by_cell_and_commits_on_release() {
    let mut ui = Ui::new();
    ui.click_debug_button();
    assert_eq!(ui.page().mode, PageMode::Resize);

    let original = ui.placements();
    let press = ui.bead_center(0, HandleEdge::Right);
    ui.press(press.0, press.1);
    assert!(ui.page().drag.is_some());
    // The claim routed the press to the page: no mode flip, no long press.
    assert_eq!(ui.page().mode, PageMode::Resize);
    assert!(ui.page().long_press.is_none());

    // Drag the right edge one full cell: the boundary snaps to width 3.
    ui.input(0, ContactPhase::Moved, press.0 + 120.0, press.1);
    let preview = ui.page().drag.as_ref().unwrap().preview.clone().unwrap();
    assert_eq!(
        (preview[0].width, preview[0].column, preview[0].row),
        (3, 1, 0)
    );
    // The wrapper keeps its committed rect while the finger is down; the
    // frame previews the grow, one cell past the wrapper's right edge. The
    // cells are 120px.
    assert_eq!((ui.rect(0).width(), ui.rect(0).height()), (240.0, 120.0));
    assert_eq!(
        (ui.frame_rect(0).x(), ui.frame_rect(0).width()),
        (160.0, 360.0)
    );
    // The dragged bead rides the live edge; the pinned beads stay home.
    assert_eq!(
        ui.bead_rect(0, HandleEdge::Right).right(),
        ui.frame_rect(0).right()
    );
    assert_eq!(ui.bead_rect(0, HandleEdge::Left).x(), ui.rect(0).x());
    // Nothing is committed while the finger is down.
    assert_eq!(ui.placements(), original);

    // A wiggle inside the same boundary changes nothing — the frame stops
    // at the page edge, clamped, however far past it the finger went.
    ui.input(0, ContactPhase::Moved, press.0 + 130.0, press.1);
    assert_eq!(
        ui.page().drag.as_ref().unwrap().preview.as_ref().unwrap(),
        &preview
    );
    assert_eq!(ui.frame_rect(0).width(), 360.0);

    ui.input(0, ContactPhase::Released, press.0 + 130.0, press.1);
    assert!(ui.page().drag.is_none());
    assert_eq!(ui.page().mode, PageMode::Resize);
    ui.assert_grid_layout(&preview);
    // The commit styles the wrapper and the frame returns to filling it.
    assert_eq!(ui.frame_rect(0), ui.rect(0));
}

#[test]
fn right_handle_shrink_fits_without_moving_anyone() {
    let mut ui = Ui::new();
    // An icon directly under item 0's left column: a shrink must leave it
    // exactly where it is.
    let icon = ui.add_icon(Placement {
        row: 1,
        column: 1,
        width: 1,
        height: 1,
    });
    ui.click_debug_button();

    let press = ui.bead_center(0, HandleEdge::Right);
    ui.press(press.0, press.1);
    // Drag the right edge one full cell inward: width 2 -> 1.
    ui.input(0, ContactPhase::Moved, press.0 - 120.0, press.1);
    let preview = ui.page().drag.as_ref().unwrap().preview.clone().unwrap();
    assert_eq!((preview[0].width, preview[0].column), (1, 1));
    // The freed cells displaced nobody: the icon keeps its placement and
    // its on-screen rect. The wrapper keeps its committed rect; the
    // frame shrinks with the finger.
    assert_eq!(preview[icon], ui.placements()[icon]);
    assert_eq!((ui.rect(icon).x(), ui.rect(icon).y()), (160.0, 180.0));
    assert_eq!(ui.rect(0).width(), 240.0);
    assert_eq!(ui.frame_rect(0).width(), 120.0);

    ui.input(0, ContactPhase::Released, press.0 - 120.0, press.1);
    ui.assert_grid_layout(&preview);
    // The shrink is committed and the frame fills the smaller wrapper.
    assert_eq!(ui.frame_rect(0), ui.rect(0));
}

#[test]
fn left_handle_grow_moves_the_anchor_and_displaces_live() {
    let mut ui = Ui::new();
    // An icon beside item 0: growing leftward covers it.
    let icon = ui.add_icon(Placement {
        row: 0,
        column: 0,
        width: 1,
        height: 1,
    });
    ui.click_debug_button();

    let press = ui.bead_center(0, HandleEdge::Left);
    ui.press(press.0, press.1);
    // One cell left: the left edge snaps to column 0, the pinned right
    // edge turns the span into 3 columns.
    ui.input(0, ContactPhase::Moved, press.0 - 120.0, press.1);
    let preview = ui.page().drag.as_ref().unwrap().preview.clone().unwrap();
    assert_eq!(
        (preview[0].column, preview[0].width, preview[0].row),
        (0, 3, 0)
    );
    // The displaced icon relocated to its nearest free cell, visibly,
    // BEFORE any release. (1, 0) holds item 3, so that's
    // the cell beside it.
    assert_eq!((preview[icon].row, preview[icon].column), (1, 1));
    assert_eq!((ui.rect(icon).x(), ui.rect(icon).y()), (160.0, 180.0));
    // The frame grew leftward with the finger, past the wrapper's left
    // edge to the page's.
    assert_eq!(
        (ui.frame_rect(0).x(), ui.frame_rect(0).width()),
        (40.0, 360.0)
    );

    ui.input(0, ContactPhase::Released, press.0 - 120.0, press.1);
    assert!(ui.page().drag.is_none());
    ui.assert_grid_layout(&preview);
    assert_eq!(ui.frame_rect(0), ui.rect(0));
}

#[test]
fn impossible_grow_keeps_the_wrapper_home_and_rolls_back() {
    let mut ui = Ui::new();
    // Fill every empty cell: whatever the grow covers has nowhere to go.
    for row in 0..ui.page().grid_size.rows {
        for column in 0..ui.page().grid_size.columns {
            if ui.page().occupancy[row][column].is_some() {
                continue;
            }
            ui.add_icon(Placement {
                row,
                column,
                width: 1,
                height: 1,
            });
        }
    }
    let original = ui.placements();
    ui.click_debug_button();

    let press = ui.bead_center(0, HandleEdge::Bottom);
    ui.press(press.0, press.1);
    // Grow downward: the icons under the new row cannot be relocated.
    ui.input(0, ContactPhase::Moved, press.0, press.1 + 120.0);
    assert!(ui.page().drag.as_ref().unwrap().preview.is_none());
    // The wrapper never left its committed rect — it is not styled
    // mid-drag — while the frame follows the finger anyway: nobody has
    // anywhere to go, but the preview still shows the attempt.
    assert_eq!((ui.rect(0).x(), ui.rect(0).y()), (160.0, 60.0));
    assert_eq!(ui.frame_rect(0).height(), 240.0);

    ui.input(0, ContactPhase::Released, press.0, press.1 + 120.0);
    assert!(ui.page().drag.is_none());
    assert_eq!(ui.page().mode, PageMode::Resize);
    ui.assert_grid_layout(&original);
    // Rolled back: the frame fills the committed wrapper again.
    assert_eq!(ui.frame_rect(0), ui.rect(0));
}

#[test]
fn cancelled_resize_restores_the_frame_and_the_grid() {
    let mut ui = Ui::new();
    let original = ui.placements();
    ui.click_debug_button();
    let press = ui.bead_center(0, HandleEdge::Right);
    ui.press(press.0, press.1);
    ui.input(0, ContactPhase::Moved, press.0 + 120.0, press.1);
    assert_eq!(ui.frame_rect(0).width(), 360.0);

    ui.input(0, ContactPhase::Cancelled, press.0 + 120.0, press.1);
    assert!(ui.page().drag.is_none());
    // Rolled back, and the frame fills the committed wrapper again.
    ui.assert_grid_layout(&original);
    assert_eq!(ui.frame_rect(0), ui.rect(0));
}

#[test]
fn resize_handles_center_on_their_edges() {
    let mut ui = Ui::new();
    ui.click_debug_button();
    assert_eq!(ui.page().mode, PageMode::Resize);

    for index in 0..ui.page().items.len() {
        let wrap = ui.rect(index);
        let top = ui.bead_rect(index, HandleEdge::Top);
        let bottom = ui.bead_rect(index, HandleEdge::Bottom);
        let left = ui.bead_rect(index, HandleEdge::Left);
        let right = ui.bead_rect(index, HandleEdge::Right);

        // Each handle hugs its wrapper edge exactly and centers along it,
        // whole-pixel rounding allowing one pixel of slack on that axis.
        // The handles are bars: longer along their edge than across it.
        assert!(top.width() > top.height() && bottom.width() > bottom.height());
        assert!(left.height() > left.width() && right.height() > right.width());
        assert_eq!(
            top.y(),
            wrap.y(),
            "item {index}: top bead hugs the top edge"
        );
        assert!(
            (top.x() + top.width() / 2.0 - (wrap.x() + wrap.width() / 2.0)).abs() <= 1.0,
            "item {index}: top bead centered, is {top:?} in {wrap:?}"
        );
        assert_eq!(
            bottom.bottom(),
            wrap.bottom(),
            "item {index}: bottom bead hugs the bottom edge"
        );
        assert!(
            (bottom.x() + bottom.width() / 2.0 - (wrap.x() + wrap.width() / 2.0)).abs() <= 1.0,
            "item {index}: bottom bead centered, is {bottom:?} in {wrap:?}"
        );
        assert_eq!(
            left.x(),
            wrap.x(),
            "item {index}: left bead hugs the left edge"
        );
        assert!(
            (left.y() + left.height() / 2.0 - (wrap.y() + wrap.height() / 2.0)).abs() <= 1.0,
            "item {index}: left bead centered, is {left:?} in {wrap:?}"
        );
        assert_eq!(
            right.right(),
            wrap.right(),
            "item {index}: right bead hugs the right edge"
        );
        assert!(
            (right.y() + right.height() / 2.0 - (wrap.y() + wrap.height() / 2.0)).abs() <= 1.0,
            "item {index}: right bead centered, is {right:?} in {wrap:?}"
        );
    }
}

#[test]
fn holding_a_bead_never_triggers_the_mode_toggle() {
    let mut ui = Ui::new();
    ui.click_debug_button();
    let press = ui.bead_center(0, HandleEdge::Right);
    ui.press(press.0, press.1);

    // The item grabbed the press, so the page never started a long press
    // for it: no timer runs.
    assert!(ui.page().drag.is_some());
    assert!(ui.page().long_press.is_none());
    assert!(
        !ui.app
            .resource::<Timers>()
            .is_running(ui.page().long_press_timer)
    );

    // A timeout landing now changes nothing: there is no pending press.
    ui.timeout();
    assert_eq!(ui.page().mode, PageMode::Resize);
    assert!(ui.page().drag.is_some());

    ui.input(0, ContactPhase::Released, press.0, press.1);
    assert!(ui.page().drag.is_none());
    assert_eq!(ui.page().mode, PageMode::Resize);
}

/// Home's area on the device: the 1080 × 1240 panel at a given scale,
/// less the status bar, in either orientation.
fn device_area(scale: f32, landscape: bool) -> (f32, f32) {
    let (w, h) = if landscape {
        (1240.0, 1080.0)
    } else {
        (1080.0, 1240.0)
    };
    (w / scale, h / scale - 36.0)
}

/// Lay Home out in a `width` × `height` window and return the first
/// page's (page, grid, pips) rects.
fn page_geometry(app: &mut App, home: NodeId, width: f32, height: f32) -> (Rect, Rect, Rect) {
    let window = app.parent(home).unwrap();
    *app.component_mut::<LayoutStyle>(window).unwrap() =
        LayoutStyle::default().size(px(width), px(height));
    app.tick();
    app.tick();
    let page = app.widget::<crate::Carousel>(home).unwrap().pages[0].id();
    let grid = app.widget::<HomePage>(page).unwrap().grid;
    let area = app.parent(grid).unwrap();
    let pips = app.children(area).unwrap()[1];
    let rect = |id: NodeId| app.component::<ComputedLayout>(id).unwrap().rect;
    (rect(page), rect(grid.id()), rect(pips))
}

/// A fresh Home in a window that is still content-sized, as one is
/// before the compositor configures it. Returns the app and Home's root.
fn unconfigured_home() -> (App, NodeId) {
    let mut app = App::new();
    app.add_module(LayoutModule)
        .add_module(PaintModule)
        .add_module(WindowModule)
        .add_module(InteractivityModule)
        .add_module(MechanixTheme::dark())
        .add_module(apps::RegistryModule {
            data_dirs: Vec::new(),
        })
        .register_component::<NavGroup>()
        .init_resource::<Timers>()
        .insert_resource(Atlas::new());
    let font = app
        .resource_mut::<Atlas>()
        .add_font(assets::fonts::GEIST_MONO)
        .unwrap();
    app.insert_resource(FontBook::new(font));
    let root = app.root();
    let window = app
        .spawn(root, window().layout(LayoutStyle::default()))
        .id();
    let home = HomeScreen.build(&mut app, window);
    (app, home)
}

fn first_page(app: &App, home: NodeId) -> NodeId {
    app.widget::<crate::Carousel>(home).unwrap().pages[0].id()
}

#[test]
fn the_grid_fits_square_cells_with_pips_below_at_every_scale_and_orientation() {
    for landscape in [false, true] {
        for scale in [2.0, 2.25, 2.5, 2.75, 3.0] {
            for mode in [PageMode::Normal, PageMode::Edit] {
                // A fresh Home each time: the grid is fitted once, to
                // the first size the window settles at.
                let (mut app, home) = unconfigured_home();
                let page = first_page(&app, home);
                let (width, height) = device_area(scale, landscape);
                page_geometry(&mut app, home, width, height);
                let fitted = GridSize::fit(Size::new(width, height - PIP_BAND));
                let case = format!("scale {scale}, landscape {landscape}, {mode:?}");
                assert_eq!(
                    app.widget::<HomePage>(page).unwrap().grid_size,
                    fitted,
                    "{case}"
                );
                // Four across the short side; landscape gains a column.
                assert_eq!(
                    (fitted.columns, fitted.rows),
                    if landscape { (5, 4) } else { (4, 4) },
                    "{case}"
                );

                // Editing shows the debug toggle; nothing else about the
                // page's layout changes with the mode.
                let button = app
                    .widget::<HomePage>(page)
                    .unwrap()
                    .debug_button
                    .unwrap()
                    .button;
                app.component_mut::<LayoutStyle>(button).unwrap().display = match mode {
                    PageMode::Normal => Display::Hidden,
                    _ => Display::Flex,
                };
                let (page_rect, grid, pips) = page_geometry(&mut app, home, width, height);
                // Layout snaps edges to whole pixels: allow one pixel.
                let top = 0.0;
                // The largest grid of the fitted shape: as wide as the
                // page, or as tall as the space above the pips' band.
                let (columns, rows) = (fitted.columns as f32, fitted.rows as f32);
                let cell = (width / columns).min((height - top - PIP_BAND) / rows);

                assert!(
                    (grid.width() - cell * columns).abs() <= 1.0,
                    "{case}: {grid:?}"
                );
                assert!(
                    (grid.height() - cell * rows).abs() <= 1.0,
                    "{case}: {grid:?}"
                );
                // Centred across, flush with the top.
                assert!(
                    (grid.x() - page_rect.x() - (width - cell * columns) / 2.0).abs() <= 1.0,
                    "{case}: {grid:?}"
                );
                assert!((grid.y() - page_rect.y() - top).abs() <= 1.0, "{case}");
                // The pips own everything from the grid to the bottom edge.
                assert!((pips.y() - grid.bottom()).abs() <= 1.0, "{case}: {pips:?}");
                assert!(
                    (pips.bottom() - page_rect.bottom()).abs() <= 1.0,
                    "{case}: {pips:?}"
                );
                assert!(pips.height() >= PIP_BAND - 1.0, "{case}: {pips:?}");
                // The debug toggle floats in the page's bottom-right corner.
                // A 1×1 item in the grid's bottom-right cell keeps both its
                // handles in reach beside it: the right bar wholly clear,
                // and at least 20px of the bottom one's grab area (the bar
                // plus 12px of slop each side) left of the button. The bars
                // are RESIZE_HANDLE_LENGTH long, RESIZE_HANDLE_THICKNESS
                // thick.
                if mode != PageMode::Normal {
                    let rect = app.component::<ComputedLayout>(button).unwrap().rect;
                    assert_eq!(
                        (rect.width(), rect.height()),
                        (DEBUG_BUTTON_SIZE, DEBUG_BUTTON_SIZE),
                        "{case}"
                    );
                    assert!(
                        (page_rect.right() - rect.right() - DEBUG_BUTTON_MARGIN).abs() <= 1.0,
                        "{case}: {rect:?}"
                    );
                    assert!(
                        (page_rect.bottom() - rect.bottom() - DEBUG_BUTTON_MARGIN).abs() <= 1.0,
                        "{case}: {rect:?}"
                    );
                    let (length, thickness) = (28.0, 6.0);
                    let right_handle = Rect::new(
                        grid.right() - thickness,
                        grid.bottom() - cell / 2.0 - length / 2.0,
                        thickness,
                        length,
                    );
                    assert!(
                        right_handle.bottom() <= rect.y() + 1.0
                            || right_handle.x() >= rect.right()
                            || right_handle.right() <= rect.x(),
                        "{case}: {right_handle:?} under {rect:?}"
                    );
                    let bottom_grab_left = grid.right() - cell / 2.0 - length / 2.0 - 12.0;
                    assert!(
                        rect.x() - bottom_grab_left >= 20.0,
                        "{case}: bottom handle reachable left of {rect:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_grid_waits_for_a_sized_window_then_keeps_its_shape() {
    let (mut app, home) = unconfigured_home();
    let page = first_page(&app, home);
    // Content-sized, the window says nothing about the screen.
    app.tick();
    app.tick();
    assert_eq!(
        app.widget::<HomePage>(page).unwrap().grid_size,
        GridSize::SQUARE
    );

    // The first real size decides it: 480 × 776 holds six rows of 120.
    page_geometry(&mut app, home, 480.0, 800.0);
    let tall = GridSize {
        rows: 6,
        columns: 4,
    };
    assert_eq!(app.widget::<HomePage>(page).unwrap().grid_size, tall);
    // Every page shares the fit, hidden or not.
    for page in app.widget::<crate::Carousel>(home).unwrap().pages.clone() {
        let page = app.widget::<HomePage>(page).unwrap();
        assert_eq!(page.grid_size, tall);
        assert_eq!(page.occupancy.len(), tall.rows);
        assert!(page.occupancy.iter().all(|row| row.len() == tall.columns));
    }

    // A later size, even a rotation, keeps the rows and columns; the grid
    // only scales to fit.
    let (_, grid, _) = page_geometry(&mut app, home, 800.0, 480.0);
    assert_eq!(app.widget::<HomePage>(page).unwrap().grid_size, tall);
    assert!(
        (grid.width() * 6.0 - grid.height() * 4.0).abs() <= 6.0,
        "{grid:?}"
    );
}

/// Item content that counts the presses and clicks reaching it, and
/// claims every press the way an interactive widget (a slider, a list)
/// would.
struct PressProbe(std::sync::Arc<std::sync::atomic::AtomicUsize>);
impl crate::items::content::ItemContent for PressProbe {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        use std::sync::atomic::Ordering;
        let card = s.spawn(parent, div().style(LayoutStyle::default().center()));
        let (pressed, clicked) = (self.0.clone(), self.0.clone());
        s.on::<Press>(card, move |ctx, e| {
            pressed.fetch_add(1, Ordering::SeqCst);
            ctx.claim_contact(e.contact);
        })
        .on::<Clicked>(card, move |_, _| {
            clicked.fetch_add(1, Ordering::SeqCst);
        });
        card
    }
}

#[test]
fn editing_keeps_every_press_from_the_widget_content() {
    use std::sync::atomic::Ordering;
    let mut ui = Ui::new();
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let placement = Placement {
        row: 2,
        column: 0,
        width: 1,
        height: 1,
    };
    let grid = ui.page().grid;
    let item = ui.app.spawn(
        grid,
        HomeItemBuilder::new(placement, PressProbe(count.clone())),
    );
    *ui.app.component_mut::<LayoutStyle>(item).unwrap() =
        item_style(ui.page().grid_size, &placement);
    ui.app
        .widget_mut::<HomePage>(ui.page)
        .unwrap()
        .items
        .push(item);
    let index = ui.page().items.len() - 1;
    let placements = ui.placements();
    ui.app.widget_mut::<HomePage>(ui.page).unwrap().occupancy =
        grid::occupancy(ui.page().grid_size, &placements).unwrap();
    ui.app.tick();
    ui.app.tick();

    // Normal: the content is live — it sees the press and the click.
    let (x, y) = ui.content_center(index);
    ui.press(x, y);
    ui.input(0, ContactPhase::Released, x, y);
    assert_eq!(count.load(Ordering::SeqCst), 2);
    assert_eq!(ui.page().mode, PageMode::Normal);

    // Edit: the item takes the press, even from a content that would
    // claim it, and the page drags the item.
    ui.set_mode(PageMode::Edit);
    ui.press(x, y);
    assert!(ui.page().drag.is_some());
    ui.input(0, ContactPhase::Released, x, y);
    assert!(ui.page().drag.is_none());

    // Resize: away from the handles, a tap is nothing at all.
    ui.set_mode(PageMode::Resize);
    ui.press(x, y);
    ui.input(0, ContactPhase::Released, x, y);
    assert!(ui.page().drag.is_none());

    assert_eq!(count.load(Ordering::SeqCst), 2);
    assert_eq!(ui.placements(), placements);
}

#[test]
fn a_long_press_on_an_item_in_resize_mode_returns_to_normal() {
    let mut ui = Ui::new();
    ui.set_mode(PageMode::Resize);
    let (x, y) = ui.content_center(0);
    ui.press(x, y);
    // The item forwarded the press; the page counts it as a long press.
    assert!(ui.page().long_press.as_ref().unwrap().forwarded);
    ui.timeout();
    assert_eq!(ui.page().mode, PageMode::Normal);
    assert!(ui.page().drag.is_none());
    ui.input(0, ContactPhase::Released, x, y);
    assert!(ui.page().long_press.is_none());
}
