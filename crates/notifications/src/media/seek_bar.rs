use std::time::Duration;

use mecha_wayland::mechanix_widgets::{
    self as mw, SliderChange, SliderContextExt, SliderSize, slider,
};
use mecha_wayland::prelude::*;

use crate::style::{color, size};

/// How far one key press seeks, in seconds.
const STEP: f32 = 5.0;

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
            .relative()
            .size(percent(100.0), px(size::MEDIA_BAR_ROW))
            .min_width(px(0.0))
            .shrink(0.0);

        let slider = s.spawn(
            me,
            slider()
                .size(SliderSize::XSmall)
                .tick_gap(0.0)
                .tick_height(px(size::MEDIA_BAR))
                .thumb_height(size::MEDIA_BAR_ROW)
                .active_color(color::MEDIA_PLAYED)
                .inactive_color(color::MEDIA_UNPLAYED)
                .style(touch_style())
                .range(0.0, max(b.length))
                .value(b.position.as_secs_f32())
                .step(STEP)
                .length(percent(100.0))
                .show_value(false)
                .disabled(!b.seekable),
        );

        s.on::<SliderChange>(slider, move |ctx, e| {
            let Ok(at) = Duration::try_from_secs_f32(e.value) else {
                return;
            };
            // A step by key has no release to wait for.
            if !ctx.widget(slider).is_some_and(mw::Slider::is_dragging) {
                ctx.emit(SeekTo(at), me);
                return;
            }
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

fn touch_style() -> LayoutStyle {
    let top = (size::MEDIA_BAR_ROW - size::MEDIA_BAR_TOUCH) / 2.0;
    LayoutStyle::default()
        .absolute()
        .inset(Insets::new(px(top), auto(), auto(), px(0.0)))
        .min_height(px(size::MEDIA_BAR_TOUCH))
}

fn max(length: Option<Duration>) -> f32 {
    length.map_or(1.0, |length| length.as_secs_f32())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::responsive::install;

    #[test]
    fn the_bar_is_solid_and_filled_to_the_position() {
        let mut app = App::new();
        app.add_module(RingModule::default());
        install(&mut app);
        let size = LayoutStyle::default().size(px(200.0), px(100.0));
        let window = app.spawn(app.root(), window().layout(size)).id();
        let bar = app.spawn(
            window,
            SeekBarBuilder {
                position: Duration::from_secs(50),
                length: Some(Duration::from_secs(100)),
                seekable: true,
            },
        );
        app.tick();
        app.tick();

        let slider = app.widget::<SeekBar>(bar).unwrap().slider;
        let height = app
            .component::<ComputedLayout>(slider)
            .unwrap()
            .rect
            .height();
        assert_eq!(height, size::MEDIA_BAR_TOUCH);

        let played = Paint::Quad(Quad::new(app.color(color::MEDIA_PLAYED)));
        let unplayed = Paint::Quad(Quad::new(app.color(color::MEDIA_UNPLAYED)));
        let mut end = 0.0;
        for &tick in app.children(slider).unwrap() {
            let rect = app.component::<ComputedLayout>(tick).unwrap().rect;
            assert_eq!(rect.x(), end, "no gap");
            assert_eq!(rect.height(), size::MEDIA_BAR);
            let expected = if rect.right() <= 100.0 {
                &played
            } else {
                &unplayed
            };
            assert_eq!(app.component::<Paint>(tick).unwrap(), expected);
            end = rect.right();
        }
        assert_eq!(end, 200.0);
    }

    #[derive(Default)]
    struct Heard {
        seeks: Vec<Duration>,
        previews: usize,
    }
    impl Resource for Heard {}

    #[test]
    fn a_step_by_key_seeks_at_once() {
        let mut app = App::new();
        app.add_module(LayoutModule)
            .add_module(PaintModule)
            .register_component::<NavItem>()
            .add_module(MechanixTheme::dark())
            .init_resource::<Heard>()
            .system(|app: &mut App, e: &Emitted<SeekTo>| {
                app.resource_mut::<Heard>().seeks.push(e.event.0);
            })
            .system(|app: &mut App, _: &Emitted<SeekPreview>| {
                app.resource_mut::<Heard>().previews += 1;
            });
        let bar = app.spawn(
            app.root(),
            SeekBarBuilder {
                position: Duration::from_secs(60),
                length: Some(Duration::from_secs(180)),
                seekable: true,
            },
        );
        let (slider, _) = app.widgets::<mw::Slider>().next().unwrap();
        app.emit(NavAdjust::Right, slider);
        app.emit(NavAdjust::Left, slider);
        app.tick();
        let heard = app.resource::<Heard>();
        assert_eq!(heard.seeks, [65, 60].map(Duration::from_secs));
        assert_eq!(heard.previews, 0, "nothing is held");
        assert!(app.widget::<SeekBar>(bar).unwrap().dragging.is_none());
    }
}
