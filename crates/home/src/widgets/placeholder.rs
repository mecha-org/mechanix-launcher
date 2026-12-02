//! A minimal [`ItemContent`] example: a placeholder card with a label.

use mecha_wayland::mechanix_widgets::prelude::{TextVariant, text};
use mecha_wayland::prelude::*;

use crate::items::HomeItem;
use crate::items::content::ItemContent;

/// A demo placeholder widget
pub struct PlaceholderWidget {
    label: String,
}

impl PlaceholderWidget {
    pub fn new(label: String) -> PlaceholderWidget {
        PlaceholderWidget { label }
    }
}

impl ItemContent for PlaceholderWidget {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        let card = s.spawn(parent, div().style(LayoutStyle::default().center()));
        let background = s.color(ColorRole::SurfaceContainer);
        let border = s.color(ColorRole::OutlineVariant);
        *s.component_mut::<Paint>(card).unwrap() =
            Paint::Quad(Quad::new(background).radius(16.0).border(1.0, border));
        s.spawn(
            card,
            text(format!("Widget {}", self.label))
                .variant(TextVariant::TitleMedium)
                .weight(FontWeight::Regular)
                .color(ColorRole::Primary)
                .max_lines(1),
        );
        card
    }
}
