use std::time::Duration;

use mecha_wayland::mechanix_widgets::{self as mw, SliderContextExt, SliderSize, slider};
use mecha_wayland::prelude::*;

pub struct SeekBar {
    slider: Handle<mw::Slider>,
    length: Option<Duration>,
}

pub struct SeekBarBuilder {
    pub position: Duration,
    pub length: Option<Duration>,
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
                .interactive(false),
        );

        SeekBar {
            slider,
            length: b.length,
        }
    }
}

pub trait SeekBarExt {
    fn set_track_position(&mut self, position: Duration);
    fn set_length(&mut self, length: Option<Duration>);
}

impl SeekBarExt for Context<'_, SeekBar> {
    fn set_track_position(&mut self, position: Duration) {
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
}

fn max(length: Option<Duration>) -> f32 {
    length.map_or(1.0, |length| length.as_secs_f32())
}
