use std::time::Duration;

use mecha_wayland::mechanix_widgets::{
    self as mw, SliderChange, SliderContextExt, SliderSize, slider,
};
use mecha_wayland::prelude::*;

pub struct SeekPreview(pub Duration);
impl Event for SeekPreview {}

pub struct SeekTo(pub Duration);
impl Event for SeekTo {}

pub struct SeekCancelled;
impl Event for SeekCancelled {}

pub struct SeekBar {
    slider: Handle<mw::Slider>,
    length: Option<Duration>,
    dragging: Option<Duration>,
}

pub struct SeekBarBuilder {
    pub position: Duration,
    pub length: Option<Duration>,
    pub seekable: bool,
}

impl Build for SeekBarBuilder {
    type Widget = SeekBar;
}

impl Widget for SeekBar {
    type Builder = SeekBarBuilder;

    fn build(b: SeekBarBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .width(percent(100.0))
            .min_width(px(0.0));

        let slider = s.spawn(
            me,
            slider()
                .size(SliderSize::XSmall)
                .range(0.0, max(b.length))
                .value(b.position.as_secs_f32())
                .length(percent(100.0))
                .show_value(false)
                .disabled(!b.seekable),
        );

        s.on::<SliderChange>(slider, move |ctx, e| {
            let Ok(at) = Duration::try_from_secs_f32(e.value) else {
                return;
            };
            ctx.me().dragging = Some(at);
            ctx.emit(SeekPreview(at), me);
        });

        s.on::<Release>(slider, move |ctx, _| {
            let Some(at) = ctx.me().dragging.take() else {
                return;
            };
            ctx.emit(SeekTo(at), me);
        });

        s.on::<PressCancelled>(slider, move |ctx, _| {
            if ctx.me().dragging.take().is_none() {
                return;
            }
            ctx.emit(SeekCancelled, me);
        });

        SeekBar {
            slider,
            length: b.length,
            dragging: None,
        }
    }
}

pub trait SeekBarExt {
    fn set_track_position(&mut self, position: Duration);
    fn set_length(&mut self, length: Option<Duration>);
    fn set_seekable(&mut self, seekable: bool);
    fn is_dragging(&mut self) -> bool;
}

impl SeekBarExt for Context<'_, SeekBar> {
    fn set_track_position(&mut self, position: Duration) {
        if self.me().dragging.is_some() {
            return;
        }
        let slider = self.me().slider;
        if let Some(mut n) = self.at(slider) {
            n.set_value(position.as_secs_f32());
        }
    }

    fn set_length(&mut self, length: Option<Duration>) {
        if self.me().length == length {
            return;
        }
        self.me().length = length;
        let slider = self.me().slider;
        if let Some(mut n) = self.at(slider) {
            n.set_range(0.0, max(length));
        }
    }

    fn set_seekable(&mut self, seekable: bool) {
        let slider = self.me().slider;
        if let Some(mut n) = self.at(slider) {
            n.set_disabled(!seekable);
        }
    }

    fn is_dragging(&mut self) -> bool {
        self.me().dragging.is_some()
    }
}

fn max(length: Option<Duration>) -> f32 {
    length.map_or(1.0, |length| length.as_secs_f32())
}
