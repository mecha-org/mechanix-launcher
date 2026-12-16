//! When each source is read next. Pure over `Instant`, so the hub's one
//! timer can be armed for the earliest deadline and tests need no clock.
//!
//! Every deadline lands on a whole wall-clock second. Sources started
//! together share one, and so do sources with different periods (the
//! disk's minute lands on one of the CPU's seconds), so however many
//! sources run, the device wakes at most once a second for all of them.
//! Other second-aligned timers in the process (the clocks) coalesce with
//! them too.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{PerSource, Source};

const SECOND: Duration = Duration::from_secs(1);

/// A deadline this close counts as due now. Covers a timer firing a
/// little early and sources whose boundaries were computed a few
/// microseconds apart, so they are read in the same wakeup.
const SLACK: Duration = Duration::from_millis(50);

/// How far the wall clock is into its current second.
pub(super) fn wall_phase() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| Duration::from_nanos(u64::from(d.subsec_nanos())))
        .unwrap_or_default()
}

/// The first whole wall-clock second at least `after` past `now`, given
/// that `now` is `phase` into its second.
fn boundary(now: Instant, phase: Duration, after: Duration) -> Instant {
    let mut wait = SECOND.saturating_sub(phase.min(SECOND));
    if wait < after {
        let short = (after - wait).as_nanos();
        let seconds = short.div_ceil(SECOND.as_nanos());
        wait += SECOND * u32::try_from(seconds).unwrap_or(u32::MAX);
    }
    now + wait
}

/// The least time from one read of `source` to its next. Half a second
/// short of the period, so a timer that fired late snaps back onto the
/// boundary instead of sliding a whole period.
pub(super) fn after_read(source: Source) -> Duration {
    source.period().saturating_sub(SECOND / 2)
}

/// Each running source's next deadline; `None` while stopped.
#[derive(Debug, Default)]
pub(super) struct Schedule {
    due: PerSource<Option<Instant>>,
}

impl Schedule {
    pub(super) fn is_running(&self, source: Source) -> bool {
        self.due[source].is_some()
    }

    /// Run `source`, `now` being `phase` into its second: its first read
    /// is due on the first second boundary at least `first` away.
    pub(super) fn start(&mut self, source: Source, now: Instant, phase: Duration, first: Duration) {
        self.due[source] = Some(boundary(now, phase, first));
    }

    pub(super) fn stop(&mut self, source: Source) {
        self.due[source] = None;
    }

    /// The sources due at `now`, each moved on to its next boundary.
    pub(super) fn take_due(&mut self, now: Instant, phase: Duration) -> PerSource<bool> {
        let mut due = PerSource::<bool>::default();
        for source in Source::ALL {
            if let Some(at) = self.due[source]
                && at <= now + SLACK
            {
                due[source] = true;
                self.due[source] = Some(boundary(now, phase, after_read(source)));
            }
        }
        due
    }

    /// The earliest deadline; `None` when nothing runs, so the timer can
    /// stop and the device sleep.
    pub(super) fn next(&self) -> Option<Instant> {
        Source::ALL.into_iter().filter_map(|s| self.due[s]).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn boundaries_land_on_whole_seconds() {
        let now = Instant::now();
        // 300 ms into a second: the next boundary is 700 ms away.
        assert_eq!(boundary(now, 300 * MS, Duration::ZERO), now + 700 * MS);
        // Too close for a 200 ms warm-up: the one after.
        assert_eq!(boundary(now, 900 * MS, 200 * MS), now + 1100 * MS);
        // A minute from a late fire still lands on a second.
        assert_eq!(
            boundary(now, 20 * MS, Duration::from_secs(59) + 500 * MS),
            now + Duration::from_secs(60) - 20 * MS
        );
    }

    #[test]
    fn sources_started_together_share_a_wakeup() {
        let now = Instant::now();
        let mut s = Schedule::default();
        s.start(Source::Cpu, now, 400 * MS, 200 * MS);
        s.start(Source::Net, now, 400 * MS, 200 * MS);
        let at = s.next().unwrap();
        assert_eq!(at, now + 600 * MS);

        let due = s.take_due(at, Duration::ZERO);
        assert!(due[Source::Cpu] && due[Source::Net] && !due[Source::Disk]);
        // Both move on one second, together.
        assert_eq!(s.next().unwrap(), at + SECOND);
        assert_eq!(s.due[Source::Cpu], s.due[Source::Net]);
    }

    #[test]
    fn a_slow_source_rides_a_fast_ones_wakeup() {
        let t0 = Instant::now();
        let mut s = Schedule::default();
        s.start(Source::Cpu, t0, Duration::ZERO, 200 * MS);
        s.start(Source::Disk, t0, Duration::ZERO, after_read(Source::Disk));
        let mut disk_reads = 0;
        let mut wakeups = 0;
        while let Some(at) = s.next() {
            if at > t0 + Duration::from_secs(121) {
                break;
            }
            wakeups += 1;
            // Fire 3 ms late, as a real timer would.
            let late = at + 3 * MS;
            let due = s.take_due(late, 3 * MS);
            assert!(due[Source::Cpu], "every wakeup reads the CPU");
            disk_reads += usize::from(due[Source::Disk]);
        }
        assert_eq!(disk_reads, 2, "the disk is read once a minute");
        assert_eq!(wakeups, 121, "no wakeup of its own for the disk");
    }

    #[test]
    fn late_fires_snap_back_to_the_boundary() {
        let now = Instant::now();
        let mut s = Schedule::default();
        s.start(Source::Cpu, now, Duration::ZERO, 200 * MS);
        let at = s.next().unwrap();
        // 40 ms late: the next read is 960 ms on, not a second.
        s.take_due(at + 40 * MS, 40 * MS);
        assert_eq!(s.next().unwrap(), at + SECOND);
    }

    #[test]
    fn stopping_everything_leaves_no_deadline() {
        let now = Instant::now();
        let mut s = Schedule::default();
        s.start(Source::Net, now, Duration::ZERO, 200 * MS);
        assert!(s.is_running(Source::Net));
        s.stop(Source::Net);
        assert_eq!(s.next(), None);
        // Nothing is due, however long it has been.
        let due = s.take_due(now + Duration::from_secs(3600), Duration::ZERO);
        assert_eq!(due, PerSource::default());
    }
}
