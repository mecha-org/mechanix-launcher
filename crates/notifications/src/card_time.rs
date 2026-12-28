use std::time::{Duration, SystemTime};

use mecha_wayland::mechanix_widgets::{self as mw, TextContextExt};
use mecha_wayland::prelude::*;

use crate::style::text;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

pub struct CardTimeBuilder {
    pub received: SystemTime,
}

pub struct CardTime {
    received: SystemTime,
    label: Handle<mw::Text>,
    timer: TimerId,
}

pub struct UpdateTime(pub SystemTime);
impl Event for UpdateTime {}

impl Build for CardTimeBuilder {
    type Widget = CardTime;
}

impl Widget for CardTime {
    type Builder = CardTimeBuilder;

    fn build(b: CardTimeBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() =
            LayoutStyle::default().align_self(Align::Start).shrink(0.0);

        let age = age(b.received);
        let label = s.spawn(
            me,
            mw::text(ago(age))
                .variant(text::CARD_TIME.variant)
                .color(text::CARD_TIME.color),
        );
        let timer = s.set_timeout(next_change(age), |ctx, _| refresh(ctx));

        s.on::<UpdateTime>(me, |ctx, e| {
            ctx.me().received = e.0;
            refresh(ctx);
        });

        CardTime {
            received: b.received,
            label,
            timer,
        }
    }
}

fn refresh(ctx: &mut Context<'_, CardTime>) {
    let age = age(ctx.me().received);
    let (label, timer) = (ctx.me().label, ctx.me().timer);
    ctx.at(label).unwrap().set_text(ago(age));
    ctx.start_timer_for(timer, next_change(age));
}

fn age(received: SystemTime) -> Duration {
    SystemTime::now()
        .duration_since(received)
        .unwrap_or_default()
}

fn ago(age: Duration) -> String {
    let secs = age.as_secs();
    match secs {
        0..MINUTE => "now".into(),
        MINUTE..HOUR => format!("{}m", secs / MINUTE),
        HOUR..DAY => format!("{}h", secs / HOUR),
        _ => format!("{}d", secs / DAY),
    }
}

fn next_change(age: Duration) -> Duration {
    let secs = age.as_secs();
    let step = match secs {
        0..HOUR => MINUTE,
        HOUR..DAY => HOUR,
        _ => DAY,
    };
    let next = (secs / step + 1) * step;
    Duration::from_secs(next) - age
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::responsive::install;

    #[test]
    fn the_label_changes_exactly_at_the_next_change() {
        for secs in [0, 59, 60, 119, 3_599, 3_600, 7_300, 86_399, 86_400, 200_000] {
            let age = Duration::from_secs(secs) + Duration::from_millis(250);
            let change = age + next_change(age);
            let before = change - Duration::from_millis(1);
            assert_eq!(ago(before), ago(age), "{secs}s");
            assert_ne!(ago(change), ago(age), "{secs}s");
        }
    }

    #[test]
    fn the_label_updates_by_itself() {
        let mut app = App::new();
        app.add_module(RingModule::default());
        install(&mut app);
        let window = app.spawn(app.root(), window()).id();
        let received = SystemTime::now() - Duration::from_millis(59_900);
        let time = app.spawn(window, CardTimeBuilder { received });
        let (label, timer) = {
            let widget = app.widget::<CardTime>(time).unwrap();
            (widget.label, widget.timer)
        };
        let native = app.widget::<mw::Text>(label).unwrap().native();
        let shown = |app: &App| app.widget::<Text>(native).unwrap().string.clone();
        assert_eq!(shown(&app), "now");

        let give_up = SystemTime::now() + Duration::from_secs(5);
        while shown(&app) == "now" && SystemTime::now() < give_up {
            app.tick();
            Ring::turn(&mut app);
        }
        assert_eq!(shown(&app), "1m");
        assert!(app.resource::<Timers>().is_running(timer), "runs again");
    }
}
