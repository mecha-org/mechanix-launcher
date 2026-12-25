use mecha_pulseaudio::*;
use mecha_wayland::mechanix_widgets::prelude::{
    SliderChange, SliderContextExt, SliderSize, slider,
};
use mecha_wayland::prelude::*;
use std::time::Duration;

use super::control_style;
use crate::util::load_icon;

use assets::icons::speaker;

const LEVEL_PERCENT: f32 = 70.0; // initial value

const ICON_SIZE: f32 = 24.0;
const SLIDER_LENGTH_PERCENT: f32 = 80.0;
const ICON_GAP_PERCENT: f32 = 5.0; // space between the icon and the slider, of the row width

const HIGH_LEVEL: u32 = 65; // after what value we use the high icon
const MUTED_ACTIVE_TICK_COLOR: ColorRole = ColorRole::SecondaryFixedDim;
const MUTED_INACTIVE_TICK_COLOR: ColorRole = ColorRole::SecondaryFixed;
const THROTTLE: Duration = Duration::from_millis(50);

pub struct VolumeSlider {
    throttle: TimerId,
    /// The latest level moved to while `throttle` runs, sent when it fires.
    pending: Option<u32>,
}

pub struct VolumeSliderBuilder;

impl Build for VolumeSliderBuilder {
    type Widget = VolumeSlider;
}

impl Widget for VolumeSlider {
    type Builder = VolumeSliderBuilder;

    fn build(_: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = control_style();

        let high = load_icon(&mut s.resource_mut::<Atlas>(), speaker::HIGH);
        let low = load_icon(&mut s.resource_mut::<Atlas>(), speaker::LOW);
        let mute = load_icon(&mut s.resource_mut::<Atlas>(), speaker::MUTE);

        let row = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .row()
                    .width(percent(100.0))
                    .height(percent(100.0))
                    .center()
                    .gap(percent(ICON_GAP_PERCENT)),
            ),
        );

        let icon_handle = s.spawn(
            row,
            icon(high) // default icon
                .style(LayoutStyle::default().shrink(0.0))
                .size(Size::new(ICON_SIZE, ICON_SIZE))
                .color(s.color(ColorRole::OnSurface)),
        );

        let slider_handle = s.spawn_with(
            row,
            slider()
                .value(LEVEL_PERCENT)
                .range(0.0, 100.0)
                .length(percent(SLIDER_LENGTH_PERCENT))
                .style(LayoutStyle::default().height(percent(100.0)))
                .size(SliderSize::Small)
                .tick_height(percent(80.0))
                .tick_gap(4.0)
                .show_value(false),
            (NavItem(true),),
        );

        s.on::<Clicked>(icon_handle, |ctx, _| toggle_muted(ctx));
        // The slider keeps Left and Right, so no key would get from it to
        // the icon: activating it does what the icon does. A tap on it
        // sets the level instead.
        s.on::<Clicked>(slider_handle, |ctx, e| {
            if e.contact.is_none() {
                toggle_muted(ctx);
            }
        });

        let throttle = s.add_timeout(THROTTLE, |ctx, event| {
            if let Some(percent) = ctx.me().pending.take() {
                ctx.signal(SetVolume(percent));
                ctx.start_timer(event.id);
            }
        });
        s.on::<SliderChange>(slider_handle, |ctx, e| {
            let percent = e.value.clamp(0.0, 100.0) as u32;
            let throttle = ctx.me().throttle;
            if ctx.timer_running(throttle) {
                ctx.me().pending = Some(percent);
            } else {
                ctx.signal(SetVolume(percent));
                ctx.start_timer(throttle);
            }
        });

        s.on::<VolumeStateEvent>(slider_handle, move |ctx, e| {
            if let VolumeState::Ready {
                volume_percent,
                muted,
            } = e.0
            {
                let outdated = ctx.me().pending.is_some();
                if let Some(mut slider) = ctx.at(slider_handle) {
                    slider.set_active_color(muted.then_some(MUTED_ACTIVE_TICK_COLOR.into()));
                    slider.set_inactive_color(muted.then_some(MUTED_INACTIVE_TICK_COLOR.into()));
                    // Don't yank the thumb while the user is moving it: this
                    // reply is a round trip behind the drag. Nor back from
                    // a level about to be sent.
                    if !outdated && !slider.me().is_dragging() {
                        slider.set_value(volume_percent.min(100) as f32);
                    }
                };

                // TODO: check if we're already muted and if our icon is
                // already set to high or low, saves resetting it
                if let Some(mut icon) = ctx.at(icon_handle) {
                    let sprite = if muted {
                        mute
                    } else if volume_percent > HIGH_LEVEL {
                        high
                    } else {
                        low
                    };
                    icon.set_sprite(sprite);
                    // set_sprite resets to the sprite's natural size
                    icon.set_size(Size::new(ICON_SIZE, ICON_SIZE));
                }
            }
        });

        VolumeSlider {
            throttle,
            pending: None,
        }
    }
}

fn toggle_muted(ctx: &mut Context<'_, VolumeSlider>) {
    if let VolumeState::Ready { muted, .. } = *ctx.resource::<VolumeState>() {
        ctx.signal(SetMuted(!muted));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Asked(Vec<bool>);
    impl Resource for Asked {}

    #[test]
    fn activating_the_slider_mutes_and_tapping_it_does_not() {
        let mut app = App::new();
        app.add_module(LayoutModule)
            .add_module(PaintModule)
            .add_module(MechanixTheme::dark())
            .add_module(RingModule::default())
            .add_module(TimerModule)
            .register_component::<NavItem>()
            .insert_resource(Atlas::new());
        app.insert_resource(VolumeState::Ready {
            volume_percent: 40,
            muted: false,
        });
        app.init_resource::<Asked>()
            .system(|app: &mut App, e: &SetMuted| app.resource_mut::<Asked>().0.push(e.0));
        app.spawn(app.root(), VolumeSliderBuilder);
        let (slider, _) = app
            .widgets::<mecha_wayland::mechanix_widgets::Slider>()
            .next()
            .unwrap();
        for contact in [Some(ContactId::Mouse), None] {
            let position = Point::ZERO;
            app.emit(Clicked { contact, position }, slider);
        }
        app.tick();
        assert_eq!(app.resource::<Asked>().0, [true]);
    }
}
