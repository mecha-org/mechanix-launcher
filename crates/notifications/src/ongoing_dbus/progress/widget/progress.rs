use mecha_wayland::mechanix_widgets::prelude::TextContextExt;
use mecha_wayland::mechanix_widgets::{self as mw, SliderContextExt, SliderSize, slider};
use mecha_wayland::prelude::*;

use super::label::{self, bytes_label};
use crate::ongoing_dbus::progress::kind::ProgressKind;
use crate::style::{color, size, space};

pub struct ProgressChanged(pub ProgressKind);
impl Event for ProgressChanged {}

pub struct ProgressViewBuilder {
    pub notification_id: u32,
    pub percent: u32,
    pub processed_bytes: u64,
    pub total_bytes: u64,
}

pub struct ProgressView {
    pub notification_id: u32,
    label: Handle<mw::Text>,
    bar: Handle<mw::Slider>,
    percent: u32,
    processed_bytes: u64,
    total_bytes: u64,
}

impl ProgressView {
    fn bar_value(&self) -> f32 {
        bar_value(self.percent, self.processed_bytes, self.total_bytes)
    }

    fn label_text(&self) -> String {
        bytes_label(self.processed_bytes, self.total_bytes)
    }
}

impl Build for ProgressViewBuilder {
    type Widget = ProgressView;
}

impl Widget for ProgressView {
    type Builder = ProgressViewBuilder;

    fn build(b: ProgressViewBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .column()
            .gap(px(space::TITLE_TO_BODY.dp()))
            .width(percent(100.0))
            .min_width(px(0.0))
            .shrink(0.0);

        let content = bytes_label(b.processed_bytes, b.total_bytes);
        let label = s.spawn(me, label::text(content));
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
                .value(bar_value(b.percent, b.processed_bytes, b.total_bytes))
                .length(percent(100.0))
                .show_value(false)
                .disabled(true),
        );

        s.on::<ProgressChanged>(me, |ctx, e| match e.0 {
            ProgressKind::Percent(percent) => ctx.set_percent(percent),
            ProgressKind::ProcessedBytes(bytes) => ctx.set_processed_bytes(bytes),
            ProgressKind::TotalBytes(bytes) => ctx.set_total_bytes(bytes),
        });

        ProgressView {
            notification_id: b.notification_id,
            label,
            bar,
            percent: b.percent,
            processed_bytes: b.processed_bytes,
            total_bytes: b.total_bytes,
        }
    }
}

fn bar_value(percent: u32, processed_bytes: u64, total_bytes: u64) -> f32 {
    if total_bytes == 0 {
        return percent as f32;
    }
    let ratio = processed_bytes as f64 / total_bytes as f64;
    (ratio * 100.0).min(100.0) as f32
}

pub trait ProgressViewExt {
    fn set_percent(&mut self, percent: u32);
    fn set_processed_bytes(&mut self, bytes: u64);
    fn set_total_bytes(&mut self, bytes: u64);
}

impl ProgressViewExt for Context<'_, ProgressView> {
    fn set_percent(&mut self, percent: u32) {
        self.me().percent = percent;
        refresh_bar(self);
    }

    fn set_processed_bytes(&mut self, bytes: u64) {
        self.me().processed_bytes = bytes;
        refresh_bar(self);
        refresh_label(self);
    }

    fn set_total_bytes(&mut self, bytes: u64) {
        self.me().total_bytes = bytes;
        refresh_bar(self);
        refresh_label(self);
    }
}

fn refresh_bar(ctx: &mut Context<'_, ProgressView>) {
    let view = ctx.me();
    let bar = view.bar;
    let value = view.bar_value();
    let Some(mut bar) = ctx.at(bar) else {
        return;
    };
    bar.set_value(value);
}

fn refresh_label(ctx: &mut Context<'_, ProgressView>) {
    let view = ctx.me();
    let label = view.label;
    let content = view.label_text();
    let Some(mut label) = ctx.at(label) else {
        return;
    };
    label.set_text(content);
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
