//! A minimal [`ItemContent`] example: a placeholder card with a label.
//!
//! Tapping the card toggles the label between the primary (orange) and
//! on-surface (white) colors, demonstrating that widgets can react to
//! click / tap events.

use std::cell::Cell;

use mecha_wayland::mechanix_widgets::prelude::{TextContextExt, TextVariant, text};
use mecha_wayland::prelude::*;

use crate::items::HomeItem;
use crate::items::content::ItemContent;

/// A demo placeholder widget
pub struct PlaceholderWidget {
    pub(crate) label: String,
}

impl ItemContent for PlaceholderWidget {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        let card = s.spawn(parent, div().style(LayoutStyle::default().center()));
        let background = s.color(ColorRole::SurfaceContainer);
        let border = s.color(ColorRole::OutlineVariant);
        *s.component_mut::<Paint>(card).unwrap() =
            Paint::Quad(Quad::new(background).radius(16.0).border(1.0, border));
        let label = s.spawn(
            card,
            text(&self.label)
                .variant(TextVariant::TitleMedium)
                .weight(FontWeight::Regular)
                .color(ColorRole::Primary)
                .max_lines(1),
        );

        // Demo interactivity: each tap flips the label's color. The contact
        // isn't claimed, so the page's long-press (edit mode) still works.
        let highlighted = Cell::new(true);
        s.on::<Clicked>(card, move |ctx, _| {
            highlighted.set(!highlighted.get());
            let role = if highlighted.get() {
                ColorRole::Primary
            } else {
                ColorRole::OnSurface
            };
            if let Some(mut t) = ctx.at(label) {
                t.set_color(role);
            }
        });

        card
    }
}
