//! Contains content related code
use mecha_wayland::mechanix_widgets::prelude::{TextVariant, text};
use mecha_wayland::prelude::*;

use crate::items::HomeItem;

// An imitation of impl Screen, except we don't need &mut App to do it, and
// we're limited to a Handle<Div> instead of any node.
pub(crate) trait ItemContent {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div>;
}

/// Temporary widget appearance and internal layout; HomeItem assigns its insets.
/// Keeping it beneath the wrapper lets placement and dragging move it as a unit.
pub fn spawn_placeholder<W: Widget>(
    s: &mut Spawner<'_, W>,
    parent: NodeId,
    number: usize,
) -> Handle<Div> {
    let card = s.spawn(parent, div().style(LayoutStyle::default().center()));
    let background = s.color(ColorRole::SurfaceContainer);
    let border = s.color(ColorRole::OutlineVariant);
    *s.component_mut::<Paint>(card).unwrap() =
        Paint::Quad(Quad::new(background).radius(16.0).border(1.0, border));
    s.spawn(
        card,
        text(format!("Widget {number}"))
            .variant(TextVariant::TitleMedium)
            .weight(FontWeight::Regular)
            .color(ColorRole::Primary)
            .max_lines(1),
    );
    card
}
