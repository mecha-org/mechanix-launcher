use std::time::Duration;

use mecha_wayland::mechanix_widgets as mw;
use mecha_wayland::mechanix_widgets::prelude::TextContextExt;
use mecha_wayland::prelude::*;
use services::mpris::{MprisPlayers, PlayerId};

use super::seek_bar::{SeekBar, SeekBarBuilder, SeekBarExt};
use crate::style::{space, text};

pub struct Progress {
    player: PlayerId,
    timer: TimerId,
    seek_bar: Handle<SeekBar>,
    time: Handle<mw::Text>,
    label: String,
}

pub struct ProgressBuilder {
    pub id: PlayerId,
}

impl Build for ProgressBuilder {
    type Widget = Progress;
}

impl Widget for Progress {
    type Builder = ProgressBuilder;

    fn build(b: ProgressBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .column()
            .width(percent(100.0))
            .min_width(px(0.0))
            .gap(px(space::MEDIA_TITLE_TO_ARTIST.dp()));

        let (pos, length, wait) = match s.resource::<MprisPlayers>().get(&b.id) {
            Some(player) => (
                player.position_now(),
                player.track.track_length,
                player.time_to_next_second(),
            ),
            None => (Duration::ZERO, None, None),
        };
        let label = label(pos, length);

        let seek_bar = s.spawn(
            me,
            SeekBarBuilder {
                position: pos,
                length,
            },
        );
        let time = s.spawn(
            me,
            mw::text(label.clone())
                .variant(text::MEDIA_ARTIST.variant)
                .color(text::MEDIA_ARTIST.color)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis),
        );

        let on_tick = |ctx: &mut Context<'_, Progress>, _: &Timeout| ctx.refresh();

        let timer = match wait {
            Some(wait) => s.set_timeout(wait, on_tick),
            None => s.add_timeout(Duration::MAX, on_tick),
        };

        Progress {
            player: b.id,
            timer,
            seek_bar,
            time,
            label,
        }
    }
}

pub trait ProgressExt {
    fn refresh(&mut self);
}

impl ProgressExt for Context<'_, Progress> {
    fn refresh(&mut self) {
        let id = self.me().player.clone();
        let Some(player) = self.resource::<MprisPlayers>().get(&id) else {
            return;
        };
        let pos = player.position_now();
        let length = player.track.track_length;
        let wait = player.time_to_next_second();

        show(self, pos, length);

        let timer = self.me().timer;
        match wait {
            Some(wait) => self.start_timer_for(timer, wait),
            None => self.cancel_timer(timer),
        };
    }
}

fn show(ctx: &mut Context<'_, Progress>, pos: Duration, length: Option<Duration>) {
    let seek_bar = ctx.me().seek_bar;
    if let Some(mut n) = ctx.at(seek_bar) {
        n.set_length(length);
        n.set_track_position(pos);
    }

    let label = label(pos, length);
    if ctx.me().label == label {
        return;
    }
    let time = ctx.me().time;
    if let Some(mut n) = ctx.at(time) {
        n.set_text(label.clone());
    }
    ctx.me().label = label;
}

fn label(pos: Duration, length: Option<Duration>) -> String {
    let Some(length) = length else {
        return mmss(pos);
    };
    format!("{} / {}", mmss(pos), mmss(length))
}

fn mmss(d: Duration) -> String {
    let secs = d.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}
