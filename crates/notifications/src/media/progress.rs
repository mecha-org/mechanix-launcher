use std::time::Duration;

use mecha_wayland::mechanix_widgets as mw;
use mecha_wayland::mechanix_widgets::prelude::TextContextExt;
use mecha_wayland::prelude::*;
use services::mpris::{MediaCommand, MprisPlayers, PlayerId};

use super::seek_bar::{SeekBar, SeekBarBuilder, SeekBarExt, SeekCancelled, SeekPreview, SeekTo};
use crate::style::text;

pub struct Progress {
    player: PlayerId,
    timer: TimerId,
    seek_bar: Handle<SeekBar>,
    elapsed: TimeLabel,
    total: TimeLabel,
}

struct TimeLabel {
    node: Handle<mw::Text>,
    shown: String,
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
            .column_reverse()
            .width(percent(100.0))
            .min_width(px(0.0));

        let (pos, length, seekable, wait) = match s.resource::<MprisPlayers>().get(&b.id) {
            Some(player) => (
                player.position_now(),
                player.track.track_length,
                player.seekable(),
                player.time_to_next_second(),
            ),
            None => (Duration::ZERO, None, false, None),
        };

        let times = s.spawn(me, div().style(times_style()));
        let elapsed = spawn_time(s, times, mmss(pos));
        let total = spawn_time(s, times, total_text(length));

        let seek_bar = s.spawn(
            me,
            SeekBarBuilder {
                position: pos,
                length,
                seekable,
            },
        );
        s.on::<SeekPreview>(seek_bar, |ctx, e| {
            set_elapsed(ctx, mmss(e.0));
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
            elapsed,
            total,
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

    set_elapsed(ctx, mmss(pos));
    set_total(ctx, total_text(length));
}

fn set_elapsed(ctx: &mut Context<'_, Progress>, text: String) {
    if ctx.me().elapsed.shown == text {
        return;
    }
    let node = ctx.me().elapsed.node;
    ctx.at(node).unwrap().set_text(text.clone());
    ctx.me().elapsed.shown = text;
}

fn set_total(ctx: &mut Context<'_, Progress>, text: String) {
    if ctx.me().total.shown == text {
        return;
    }
    let node = ctx.me().total.node;
    ctx.at(node).unwrap().set_text(text.clone());
    ctx.me().total.shown = text;
}

fn spawn_time(s: &mut Spawner<'_, Progress>, times: Handle<Div>, shown: String) -> TimeLabel {
    let node = s.spawn(
        times,
        mw::text(shown.clone())
            .variant(text::MEDIA_TIME.variant)
            .color(text::MEDIA_TIME.color)
            .max_lines(1),
    );
    TimeLabel { node, shown }
}

fn total_text(length: Option<Duration>) -> String {
    length.map(mmss).unwrap_or_default()
}

fn times_style() -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .justify(Justify::SpaceBetween)
        .width(percent(100.0))
}

fn mmss(d: Duration) -> String {
    let secs = d.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}
