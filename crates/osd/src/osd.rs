use std::time::Duration;

use mecha_wayland::prelude::*;

use crate::osd_signal::{OsdKind, ShowOsd};
use crate::volume::VolumeOsdBuilder;

const HIDE_AFTER: Duration = Duration::from_millis(1500);

const PANEL_HEIGHT: f32 = 50.0;
const PANEL_PADDING: f32 = 8.0;
const EDGE_GAP: f32 = 2.0;

pub struct OsdBuilder;

pub struct Osd;
impl Build for OsdBuilder {
    type Widget = Osd;
}

pub(crate) struct Active(pub OsdKind);
impl Event for Active {}

pub(crate) struct OsdHidden;
impl Event for OsdHidden {}

impl Widget for Osd {
    type Builder = OsdBuilder;

    fn build(_: OsdBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .fill()
            .row()
            .align_items(Align::Center)
            .padding(Insets::new(px(0.0), px(0.0), px(0.0), percent(EDGE_GAP)))
            .hidden();

        let panel_style = LayoutStyle::default()
            .height(percent(PANEL_HEIGHT))
            .padding_all(px(PANEL_PADDING))
            .column()
            .center();
        let panel = s.spawn(
            me,
            div()
                .background(s.color(ColorRole::SurfaceContainer))
                .style(panel_style),
        );

        let volume = s.spawn(panel, VolumeOsdBuilder);
        let children: Vec<NodeId> = vec![volume.id()];

        let hide = s.add_timeout(HIDE_AFTER, move |ctx, _| {
            ctx.emit(OsdHidden, me);
        });

        s.on::<ShowOsd>(me, move |ctx, e| {
            ctx.set_display(Display::Flex);
            ctx.emit(Active(e.0), children.clone());
            ctx.start_timer(hide);
        });

        s.on::<OsdHidden>(me, |ctx, _| {
            ctx.set_display(Display::Hidden);
        });

        Self
    }
}
