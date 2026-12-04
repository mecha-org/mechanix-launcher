//! A minimal [`ItemContent`] example: a digital clock card.
//!
//! This is the reference for writing home-screen widget content. Implement
//! [`ItemContent`], spawn your root `Div` under the given parent, and keep
//! everything inside it. The division of ownership is the whole contract:
//! `HomeItem` owns the root's OUTER box (absolute position and the
//! editing-control margin), while this widget owns its internals — colors,
//! children, and layout. Nothing here fights the wrapper, so nothing here
//! breaks when the page drags, resizes, or rearranges the item.

use mecha_wayland::mechanix_widgets::prelude::{ClockInterval, TextVariant, clock};
use mecha_wayland::prelude::*;

use crate::items::HomeItem;
use crate::items::content::ItemContent;

/// A demo widget: the local time, live, on a themed card.
pub struct DigitalClock;

impl ItemContent for DigitalClock {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        // No position, no size, no insets on the root: HomeItem assigns the
        // outer box after this returns. Internal layout only.
        let root = s.spawn(parent, div().style(LayoutStyle::default().center()));

        let background = s.color(ColorRole::SurfaceContainer);
        let border = s.color(ColorRole::OutlineVariant);
        *s.component_mut::<Paint>(root).unwrap() =
            Paint::Quad(Quad::new(background).radius(16.0).border(1.0, border));

        // The framework's live clock: local time, re-armed at every
        // wall-clock minute boundary. The app needs RingModule and
        // TimerModule installed for it to tick.
        s.spawn(
            root,
            clock("%H:%M")
                .interval(ClockInterval::Minute)
                .variant(TextVariant::HeadlineMedium)
                .weight(FontWeight::Regular)
                .color(ColorRole::OnSurface),
        );

        root
    }
}
