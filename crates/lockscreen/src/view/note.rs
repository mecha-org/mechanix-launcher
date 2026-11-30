//! The line under the entry: the model's message, or while the PIN waits,
//! that it does, under a clock of how long is left, counted down a second
//! at a time. The count runs to the wait's own seconds, each step at the
//! next whole second left; the wait's end is [`unlock`](crate::unlock)'s
//! to act on.

use std::time::{Duration, Instant};

use mecha_wayland::mechanix_widgets::prelude::TextContextExt;
use mecha_wayland::prelude::*;

use super::{LockView, State, Tone};

/// Under the clock while the PIN waits.
const WAITING: &str = "Too many attempts. You can try your PIN again when the timer ends.";

/// The countdown's timer, stopped until a wait shows.
pub(super) fn add_countdown(s: &mut Spawner<'_, LockView>) -> TimerId {
    s.add_timeout(Duration::from_secs(1), |ctx, _| sync(ctx))
}

/// The line and the clock as the model has them, and the countdown's next
/// step.
pub(super) fn sync(ctx: &mut Context<'_, LockView>) {
    let (p, countdown, m) = {
        let v = ctx.me();
        (v.parts, v.countdown, v.shown.clone())
    };
    let left = match m.state {
        State::Held { until } => Some(until.saturating_duration_since(Instant::now())),
        _ => None,
    };
    let (text, tone) = match (left, &m.message) {
        (Some(_), _) => (WAITING.to_owned(), Tone::Plain),
        (None, Some(n)) => (n.text.clone(), n.tone),
        (None, None) => (String::new(), Tone::Plain),
    };
    let mut t = ctx.at(p.note).unwrap();
    t.set_text(text);
    t.set_color(match tone {
        Tone::Plain => ColorRole::OnSurfaceVariant,
        Tone::Error => ColorRole::Error,
        Tone::Accent => ColorRole::Primary,
    });
    let mut c = ctx.at(p.clock).unwrap();
    c.set_text(left.map(clock).unwrap_or_default());
    c.set_display(if left.is_some() {
        Display::Flex
    } else {
        Display::Hidden
    });
    match left {
        Some(left) if !left.is_zero() => {
            ctx.start_timer_for(countdown, to_whole_second(left));
        }
        _ => {
            ctx.cancel_timer(countdown);
        }
    }
}

/// What is left of a wait, on a clock: `09:42`, and `1:09:42` past an
/// hour; rounded up, so it reads `00:00` only once the wait is over.
fn clock(left: Duration) -> String {
    let s = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// How long until `left` is a whole number of seconds: a second, when it
/// is one already.
fn to_whole_second(left: Duration) -> Duration {
    match left.subsec_nanos() {
        0 => Duration::from_secs(1),
        n => Duration::from_nanos(n.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_rounds_up() {
        let at = |ms| clock(Duration::from_millis(ms));
        assert_eq!(at(0), "00:00");
        assert_eq!(at(1), "00:01");
        assert_eq!(at(59_250), "01:00");
        assert_eq!(at(582_000), "09:42");
        assert_eq!(at(3_599_000), "59:59");
        assert_eq!(at(3_600_000), "1:00:00");
        assert_eq!(at(86_400_000), "24:00:00");
    }
}
