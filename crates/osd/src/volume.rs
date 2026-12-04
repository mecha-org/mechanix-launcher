use assets::icons::speaker;
use mecha_pulseaudio::{VolumeState, VolumeStateEvent};
use mecha_wayland::mechanix_widgets::prelude::{SliderContextExt, slider};
use mecha_wayland::prelude::*;

use crate::osd::Active;
use crate::osd_signal::OsdKind;

const ICON_SIZE: f32 = 24.0;
const HIGH_LEVEL: u32 = 65;

const SLIDER_LENGTH: f32 = 75.0;
const TICK_LENGTH: f32 = 20.0;
const TICK_GAP: f32 = 5.0;
const GAP: f32 = 5.0;

pub struct VolumeOsd;

pub struct VolumeOsdBuilder;

impl Build for VolumeOsdBuilder {
    type Widget = VolumeOsd;
}

#[derive(Clone, Copy)]
struct Icons {
    high: SpriteId,
    low: SpriteId,
    mute: SpriteId,
}

impl Icons {
    fn for_state(self, volume_percent: u32, muted: bool) -> SpriteId {
        if muted {
            return self.mute;
        }
        if volume_percent > HIGH_LEVEL {
            return self.high;
        }
        self.low
    }
}

impl Widget for VolumeOsd {
    type Builder = VolumeOsdBuilder;

    fn build(_: VolumeOsdBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .height(percent(100.0))
            .column()
            .center()
            .gap(percent(GAP))
            .hidden();

        let icons = {
            let mut atlas = s.resource_mut::<Atlas>();
            Icons {
                high: load_icon(&mut atlas, speaker::HIGH),
                low: load_icon(&mut atlas, speaker::LOW),
                mute: load_icon(&mut atlas, speaker::MUTE),
            }
        };

        let (level, muted) = match *s.resource::<VolumeState>() {
            VolumeState::Ready {
                volume_percent,
                muted,
            } => (volume_percent, muted),
            _ => (0, false),
        };

        let bar = s.spawn(
            me,
            slider()
                .vertical()
                .range(0.0, 100.0)
                .value(level.min(100) as f32)
                .length(percent(SLIDER_LENGTH))
                .tick_width(px(TICK_LENGTH))
                .tick_gap(TICK_GAP)
                .thumb_height(TICK_LENGTH)
                .show_value(false)
                .interactive(false),
        );

        let speaker_icon = s.spawn(
            me,
            icon(icons.for_state(level, muted))
                .style(LayoutStyle::default().shrink(0.0))
                .size(Size::new(ICON_SIZE, ICON_SIZE))
                .color(s.color(ColorRole::OnSurface)),
        );

        s.on::<Active>(me, |ctx, e| {
            let display = match e.0 {
                OsdKind::Volume => Display::Flex,
            };
            ctx.set_display(display);
        });

        s.on::<VolumeStateEvent>(me, move |ctx, e| {
            let VolumeState::Ready {
                volume_percent,
                muted,
            } = e.0
            else {
                return;
            };
            if let Some(mut bar) = ctx.at(bar) {
                bar.set_value(volume_percent.min(100) as f32);
            }
            if let Some(mut speaker_icon) = ctx.at(speaker_icon) {
                speaker_icon.set_sprite(icons.for_state(volume_percent, muted));
                speaker_icon.set_size(Size::new(ICON_SIZE, ICON_SIZE));
            }
        });

        VolumeOsd
    }
}

fn load_icon(atlas: &mut Atlas, svg: &'static [u8]) -> SpriteId {
    atlas
        .insert_svg(svg, ICON_SIZE as u32)
        .expect("embedded icon SVG should render and fit in the atlas")
}
