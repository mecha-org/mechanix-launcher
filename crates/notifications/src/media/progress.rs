use std::time::Duration;

use mecha_wayland::mechanix_widgets as mw;
use mecha_wayland::mechanix_widgets::prelude::TextContextExt;
use mecha_wayland::prelude::*;
use services::mpris::{MediaCommand, MprisPlayers, PlayerId};

use super::seek_bar::{SeekBar, SeekBarBuilder, SeekBarExt, SeekCancelled, SeekPreview, SeekTo};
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

        let (pos, length, seekable, wait) = match s.resource::<MprisPlayers>().get(&b.id) {
            Some(player) => (
                player.position_now(),
                player.track.track_length,
                player.seekable(),
                player.time_to_next_second(),
            ),
            None => (Duration::ZERO, None, false, None),
        };
        let label = time_label(pos, length);

        let seek_bar = s.spawn(
            me,
            SeekBarBuilder {
                position: pos,
                length,
                seekable,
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

        s.on::<SeekPreview>(seek_bar, |ctx, e| {
            let id = ctx.me().player.clone();
            let length: Option<Duration> = ctx
                .resource::<MprisPlayers>()
                .get(&id)
                .and_then(|p| p.track.track_length);
            set_label(ctx, time_label(e.0, length));
        });

        s.on::<SeekTo>(seek_bar, |ctx, e| {
            let id = ctx.me().player.clone();
            ctx.signal(MediaCommand::SetPosition(id, e.0));
        });

        s.on::<SeekCancelled>(seek_bar, |ctx, _| ctx.refresh());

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
        let seekable = player.seekable();
        let wait = player.time_to_next_second();

        show(self, pos, length, seekable);

        let timer = self.me().timer;
        match wait {
            Some(wait) => self.start_timer_for(timer, wait),
            None => self.cancel_timer(timer),
        };
    }
}

fn show(ctx: &mut Context<'_, Progress>, pos: Duration, length: Option<Duration>, seekable: bool) {
    let seek_bar = ctx.me().seek_bar;
    let Some(mut n) = ctx.at(seek_bar) else {
        return;
    };
    if n.is_dragging() {
        return;
    }
    n.set_length(length);
    n.set_seekable(seekable);
    n.set_track_position(pos);

    set_label(ctx, time_label(pos, length));
}

fn set_label(ctx: &mut Context<'_, Progress>, label: String) {
    if ctx.me().label == label {
        return;
    }
    let time = ctx.me().time;
    if let Some(mut n) = ctx.at(time) {
        n.set_text(label.clone());
    }
    ctx.me().label = label;
}

fn time_label(pos: Duration, length: Option<Duration>) -> String {
    let Some(length) = length else {
        return mmss(pos);
    };
    format!("{} / {}", mmss(pos), mmss(length))
}

fn mmss(d: Duration) -> String {
    let secs = d.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}
