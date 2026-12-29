//! Telling the compositor the user is active, for input it doesn't get
//! itself: a gamepad's. It counts as a key or a touch does, so the screen
//! stays on (`mx_user_activity_v1`).

use std::time::{Duration, Instant};

use mecha_wayland::prelude::*;

/// The least time between two reports. Idle timeouts are far longer.
const INTERVAL: Duration = Duration::from_secs(1);

struct Activity {
    /// `None` if the compositor doesn't offer it.
    global: Option<MxUserActivityV1>,
    reported: Option<Instant>,
}
impl Resource for Activity {}

/// The user did something. Call it for every input: it sends no more than
/// one report a second, and nothing without `mx_user_activity_v1`.
pub fn report_activity(app: &mut App) {
    report_at(app, Instant::now());
}

fn report_at(app: &mut App, now: Instant) {
    if !app.has_resource::<Activity>() {
        if !(app.has_resource::<Wayland>() && app.has_resource::<WlSeat>()) {
            return;
        }
        let global = {
            let (globals, mut wl) = app.query::<(Res<Globals>, ResMut<Wayland>)>();
            globals.bind_if_offered::<MxUserActivityV1>(&mut wl, 1)
        };
        if global.is_none() {
            tracing::info!(
                "the compositor takes no activity reports: gamepads won't keep it awake"
            );
        }
        app.insert_resource(Activity {
            global,
            reported: None,
        });
    }
    let (mut activity, mut wl, seat) =
        app.query::<(ResMut<Activity>, ResMut<Wayland>, Res<WlSeat>)>();
    let Some(global) = activity.global else {
        return;
    };
    if activity
        .reported
        .is_some_and(|last| now.saturating_duration_since(last) < INTERVAL)
    {
        return;
    }
    activity.reported = Some(now);
    global.report(&mut wl, *seat);
}

#[cfg(test)]
mod tests {
    use wayland::fake::Fake;

    use super::*;

    const REGISTRY: ObjectId = ObjectId(2);
    const OP_REPORT: u16 = 1;

    fn fake(globals: &[(&str, u32)]) -> Fake {
        let mut f = Fake::new(globals, |m| m.bind::<WlSeat>());
        f.turn();
        f.requests();
        f
    }

    /// The seats reported since the last look.
    fn reports(f: &mut Fake) -> Vec<Option<ObjectId>> {
        f.turn();
        f.requests()
            .iter()
            .filter(|r| r.sender != REGISTRY && r.opcode == OP_REPORT)
            .map(|r| r.reader().object())
            .collect()
    }

    #[test]
    fn a_burst_of_input_is_one_report_a_second() {
        let mut f = fake(&[("wl_seat", 9), ("mx_user_activity_v1", 1)]);
        let seat = f.app.resource::<WlSeat>().id();
        let start = Instant::now();
        let at = |f: &mut Fake, ms| report_at(&mut f.app, start + Duration::from_millis(ms));
        for ms in [0, 10, 999] {
            at(&mut f, ms);
        }
        assert_eq!(reports(&mut f), [Some(seat)]);
        at(&mut f, 1000);
        assert_eq!(reports(&mut f), [Some(seat)]);
    }

    #[test]
    fn without_the_global_nothing_is_sent() {
        let mut f = fake(&[("wl_seat", 9)]);
        report_activity(&mut f.app);
        f.turn();
        let sent = f.requests();
        assert!(sent.is_empty(), "{sent:?}");
    }
}
