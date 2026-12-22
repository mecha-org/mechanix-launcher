use mecha_wayland::mechanix_widgets::{self as mw, SliderContextExt, SliderSize, slider};
use mecha_wayland::prelude::*;

use super::kind::ProgressKind;
use crate::style::{color, size};

pub struct ProgressChanged(pub ProgressKind);
impl Event for ProgressChanged {}

pub struct ProgressViewBuilder {
    pub notification_id: u32,
}

pub struct ProgressView {
    pub notification_id: u32,
    bar: Handle<mw::Slider>,
}

impl Build for ProgressViewBuilder {
    type Widget = ProgressView;
}

impl Widget for ProgressView {
    type Builder = ProgressViewBuilder;

    fn build(b: ProgressViewBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .size(percent(100.0), px(size::MEDIA_BAR_ROW))
            .min_width(px(0.0))
            .shrink(0.0);

        let bar = s.spawn(
            me,
            slider()
                .size(SliderSize::XSmall)
                .tick_gap(0.0)
                .tick_height(px(size::MEDIA_BAR))
                .thumb_height(size::MEDIA_BAR_ROW)
                .active_color(color::MEDIA_PLAYED)
                .inactive_color(color::MEDIA_UNPLAYED)
                .range(0.0, 100.0)
                .value(0.0)
                .length(percent(100.0))
                .show_value(false)
                .disabled(true),
        );

        s.on::<ProgressChanged>(me, |ctx, e| match e.0 {
            ProgressKind::Percent(percent) => ctx.set_percent(percent),
        });

        ProgressView {
            notification_id: b.notification_id,
            bar,
        }
    }
}

pub trait ProgressViewExt {
    fn set_percent(&mut self, percent: u32);
}

impl ProgressViewExt for Context<'_, ProgressView> {
    fn set_percent(&mut self, percent: u32) {
        let bar = self.me().bar;
        let Some(mut bar) = self.at(bar) else {
            return;
        };
        bar.set_value(percent as f32);
    }
}

pub fn update(app: &mut App, notification_id: u32, change: ProgressKind) {
    let views: Vec<NodeId> = app
        .widgets::<ProgressView>()
        .filter(|(_, view)| view.notification_id == notification_id)
        .map(|(node, _)| node)
        .collect();
    for view in views {
        app.emit(ProgressChanged(change), view);
    }
}
