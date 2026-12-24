use mecha_wayland::prelude::*;

use crate::card::{content_style, ongoing_kind};
use crate::card_body::CardBodyBuilder;
use crate::card_icon::CardIconBuilder;
use crate::card_time::CardTimeBuilder;
use crate::notification_store::Entry;
use crate::ongoing_dbus::interface::CardPlace;
use crate::style::color;

pub struct HeadsupCardBuilder {
    pub entry: Entry,
}

pub struct HeadsupCard;

impl Build for HeadsupCardBuilder {
    type Widget = HeadsupCard;
}

impl Widget for HeadsupCard {
    type Builder = HeadsupCardBuilder;

    fn build(b: HeadsupCardBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        let entry = b.entry;
        *s.component_mut::<LayoutStyle>(me).unwrap() =
            content_style(0.0).width(percent(100.0)).shrink(0.0);
        *s.component_mut::<Paint>(me).unwrap() = Paint::Quad(Quad::new(s.color(color::ROW_UNREAD)));

        s.spawn(
            me,
            CardIconBuilder {
                image: entry.notification.image,
            },
        );
        s.spawn(
            me,
            CardBodyBuilder {
                notification_id: entry.id,
                summary: entry.notification.summary,
                runs: entry.notification.body.into_runs(),
                actions: entry.notification.actions,
                ongoing: ongoing_kind(&entry.source),
                place: CardPlace::Banner,
            },
        );
        s.spawn(
            me,
            CardTimeBuilder {
                received: entry.received_time,
            },
        );

        HeadsupCard
    }
}
