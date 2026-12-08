//! Actual layout of the content box and editing badge, without a compositor.

use super::*;
use crate::widgets::PlaceholderWidget;
use mecha_wayland::mechanix_widgets::prelude::FontBook;

struct Ui {
    app: App,
    item: Handle<HomeItem>,
}

impl Ui {
    fn new() -> Self {
        let mut app = App::new();
        app.add_module(LayoutModule)
            .add_module(PaintModule)
            .add_module(WindowModule)
            .add_module(MechanixTheme::dark())
            .insert_resource(Atlas::new());
        let font = app
            .resource_mut::<Atlas>()
            .add_font(assets::fonts::GEIST_MONO)
            .unwrap();
        app.insert_resource(FontBook::new(font));
        let window = app.spawn(
            app.root(),
            window().layout(LayoutStyle::default().size(px(600.0), px(900.0))),
        );
        let item = app.spawn(
            window,
            HomeItemBuilder::new(
                Placement {
                    row: 0,
                    column: 0,
                    width: 1,
                    height: 1,
                },
                PlaceholderWidget {
                    label: "1".to_string(),
                },
            ),
        );
        let mut ui = Self { app, item };
        ui.resize(120.0, 200.0);
        ui
    }

    fn settle(&mut self) {
        // One pass would do now that content insets are assigned at build
        // time; the extra tick is harmless habit from the handler era.
        self.app.tick();
        self.app.tick();
    }

    fn resize(&mut self, width: f32, height: f32) {
        *self.app.component_mut::<LayoutStyle>(self.item).unwrap() = LayoutStyle::default()
            .absolute()
            .inset(Insets::new(px(60.0), auto(), auto(), px(40.0)))
            .size(px(width), px(height));
        self.settle();
    }

    /// The content box fills the wrapper's footprint minus `mode`'s inset
    /// on every side: the small half-gap in Normal, the editing controls'
    /// margin in Edit and Resize.
    fn assert_fill(&self, mode: PageMode) {
        let insets = content_insets(mode);
        let item = self.app.widget::<HomeItem>(self.item).unwrap();
        let outer = self
            .app
            .component::<ComputedLayout>(self.item)
            .unwrap()
            .rect;
        let inner = self
            .app
            .component::<ComputedLayout>(item.content)
            .unwrap()
            .rect;
        assert_eq!(inner.x(), outer.x() + insets);
        assert_eq!(inner.y(), outer.y() + insets);
        assert_eq!(inner.width(), outer.width() - 2.0 * insets);
        assert_eq!(inner.height(), outer.height() - 2.0 * insets);
        // HomeItem owns only the outer box: the content's internal
        // centering is untouched by outer geometry changes.
        let style = self.app.component::<LayoutStyle>(item.content).unwrap();
        let centered = LayoutStyle::default().center();
        assert_eq!(style.justify, centered.justify);
        assert_eq!(style.align_items, centered.align_items);
    }
}

#[test]
fn content_fills_the_footprint_beside_the_control_margin() {
    let mut ui = Ui::new();
    ui.assert_fill(PageMode::Normal);
    ui.resize(240.0, 100.0);
    ui.assert_fill(PageMode::Normal);
    ui.resize(300.0, 300.0);
    ui.assert_fill(PageMode::Normal);

    // A wrapper smaller than the Normal gap clamps the box to nothing.
    let gap = 2.0 * content_insets(PageMode::Normal);
    ui.resize(gap, gap);
    let item = ui.app.widget::<HomeItem>(ui.item).unwrap();
    let rect = self_rect(&ui.app, item.content);
    assert_eq!((rect.width(), rect.height()), (0.0, 0.0));
}

/// Read a node's computed rect without the test fixture's helpers.
fn self_rect(app: &App, node: impl Into<NodeId>) -> Rect {
    app.component::<ComputedLayout>(node).unwrap().rect
}

#[test]
fn hiding_and_showing_the_wrapper_restores_the_content_box() {
    let mut ui = Ui::new();
    ui.app
        .component_mut::<LayoutStyle>(ui.item)
        .unwrap()
        .display = Display::Hidden;
    ui.settle();
    let content = ui.app.widget::<HomeItem>(ui.item).unwrap().content;
    let rect = self_rect(&ui.app, content);
    assert_eq!((rect.width(), rect.height()), (0.0, 0.0));
    ui.app
        .component_mut::<LayoutStyle>(ui.item)
        .unwrap()
        .display = Display::Flex;
    ui.settle();
    ui.assert_fill(PageMode::Normal);
}

#[test]
fn editing_modes_show_their_controls_and_shrink_the_content_to_clear_them() {
    let mut ui = Ui::new();
    let badge = ui.app.widget::<HomeItem>(ui.item).unwrap().x_button;
    assert_eq!(
        ui.app.component::<LayoutStyle>(badge).unwrap().display,
        Display::Hidden
    );
    for mode in [
        PageMode::Edit,
        PageMode::Normal,
        PageMode::Resize,
        PageMode::Normal,
    ] {
        ui.app.emit(HomePageModeChanged(mode), ui.item);
        ui.settle();
        ui.assert_fill(mode);
        let rect = self_rect(&ui.app, badge);
        if mode == PageMode::Edit {
            assert_eq!(
                (rect.width(), rect.height()),
                (X_BUTTON_SIZE, X_BUTTON_SIZE)
            );
            assert_eq!(rect.x(), 40.0 + 120.0 - X_BUTTON_SIZE);
            assert_eq!(rect.y(), 60.0);
            // The × lives entirely in the control margin above the content.
            let content = ui.app.widget::<HomeItem>(ui.item).unwrap().content;
            let content_rect = self_rect(&ui.app, content);
            assert!(rect.y() + rect.height() <= content_rect.y());
        } else {
            assert_eq!((rect.width(), rect.height()), (0.0, 0.0));
        }
    }
}
