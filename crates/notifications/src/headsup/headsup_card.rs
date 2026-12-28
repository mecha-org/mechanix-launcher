use mecha_wayland::prelude::*;

use super::banner::BannerSignal;
use super::close_button::CloseButtonBuilder;
use super::{BannerMoved, SHOW_FOR};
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
        start_timer(s, &b.entry);
        draw(s, me, b.entry);
        s.on::<OnChanged<ComputedLayout>>(me, |ctx, _| ctx.signal(BannerMoved));

        HeadsupCard
    }
}

fn draw(s: &mut Spawner<'_, HeadsupCard>, me: Handle<HeadsupCard>, entry: Entry) {
    let ongoing = ongoing_kind(&entry.source);
    *s.component_mut::<LayoutStyle>(me).unwrap() =
        content_style(0.0).width(percent(100.0)).shrink(0.0);
    *s.component_mut::<Paint>(me).unwrap() = Paint::Quad(Quad::new(s.color(color::ROW_UNREAD)));

    s.spawn(
        me,
        CardIconBuilder {
            notification: entry.id,
        },
    );
    s.spawn(
        me,
        CardBodyBuilder {
            notification_id: entry.id,
            summary: entry.notification.summary,
            runs: entry.notification.body.into_runs(),
            actions: entry.notification.actions,
            ongoing,
            place: CardPlace::Banner,
            hints: entry.notification.hints.unwrap_or_default(),
        },
    );
    s.spawn(
        me,
        CardTimeBuilder {
            received: entry.received_time,
        },
    );
    s.spawn(
        me,
        CloseButtonBuilder {
            notification_id: entry.id,
            ongoing,
        },
    );
}

fn start_timer(s: &mut Spawner<'_, HeadsupCard>, entry: &Entry) {
    if !entry.urgency().times_out() {
        return;
    }
    let id = entry.id;
    s.set_timeout(SHOW_FOR, move |ctx, _| {
        ctx.signal(BannerSignal::Closed(id));
    });
}
