//! System stats for the info widgets: CPU load, disk usage and network
//! rate, pushed to the widgets that watch them while they are on screen.
//!
//! A widget calls [`WatchStats::watch`] from its build with a handler for
//! one stat ([`CpuLoad`], [`DiskUsage`] or [`NetRate`]); each is an
//! [`Event`] emitted at the watching node. Widgets never poll and never
//! hold a timer for this. Everything else lives behind that call:
//!
//! - **Probes** (`probe`): the only code that knows `sysinfo`. They turn
//!   its types into the three stats above, so a probe can move to raw
//!   `/proc` parsing without touching a widget.
//! - **Schedule** (`schedule`): one deadline per running source, every one
//!   on a whole wall-clock second, so all sources share wakeups.
//! - **Hub** (`hub`): a hidden node owning the one timer, armed for the
//!   earliest deadline and stopped when nothing runs. A source runs only
//!   while a watcher of it is on screen. Off screen means: an ancestor is
//!   `Display::Hidden` (another home page shown, home closed over an app),
//!   the screen is off, the session is locked, or the system is going to
//!   sleep. Those are re-checked when layout recomputes and on the power,
//!   sleep and lock signals, never on a timer.
//!
//! On one thread, the costs that matter are wakeups and redraws, not the
//! reads. So: one timer for everything, nothing armed while nothing is
//! watched, and CPU and disk stats emitted only when they change. A
//! watcher that comes back on screen gets the last CPU and disk value at
//! once; the network rate is a time series and isn't replayed.
//!
//! [`install`] sets it up; `HomeScreen` calls it before spawning any
//! widget.

use std::ops::{Index, IndexMut};
use std::time::Duration;

use mecha_wayland::prelude::*;

mod hub;
mod probe;
mod schedule;

pub(crate) use hub::install;

/// How often the CPU load is read: how quickly the CPU gauge follows it.
const CPU_PERIOD: Duration = Duration::from_secs(1);
/// How often the disk is read. Usage barely moves, and a `statvfs` is the
/// one read here that can block.
const DISK_PERIOD: Duration = Duration::from_secs(60);
/// How often the network rate is read: one bar of the network graph.
const NET_PERIOD: Duration = Duration::from_secs(1);

/// What a stat is read from. Each runs only while a watcher of it is on
/// screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Cpu,
    Disk,
    Net,
}

impl Source {
    const ALL: [Source; 3] = [Source::Cpu, Source::Disk, Source::Net];

    fn period(self) -> Duration {
        match self {
            Source::Cpu => CPU_PERIOD,
            Source::Disk => DISK_PERIOD,
            Source::Net => NET_PERIOD,
        }
    }
}

/// One `T` per [`Source`], indexed by it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct PerSource<T>([T; Source::ALL.len()]);

impl<T> Index<Source> for PerSource<T> {
    type Output = T;
    fn index(&self, source: Source) -> &T {
        &self.0[source as usize]
    }
}

impl<T> IndexMut<Source> for PerSource<T> {
    fn index_mut(&mut self, source: Source) -> &mut T {
        &mut self.0[source as usize]
    }
}

/// Overall CPU load across every core, a whole percentage in `0..=100`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CpuLoad(u8);
impl Event for CpuLoad {}

impl CpuLoad {
    /// Rounded and clamped to `0..=100`; NaN reads as 0.
    fn from_percent(percent: f32) -> Self {
        CpuLoad(percent.round().clamp(0.0, 100.0) as u8)
    }

    pub(crate) fn percent(self) -> u8 {
        self.0
    }
}

/// How full the user data partition is, in bytes. `used <= total`, and
/// `total > 0`. Used counts space reserved for root, as `df` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DiskUsage {
    pub(crate) used: u64,
    pub(crate) total: u64,
}
impl Event for DiskUsage {}

/// Bytes per second received and sent together over the device's ways out
/// (the interfaces carrying a default route), averaged since the last
/// reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NetRate(pub(crate) u64);
impl Event for NetRate {}

/// Whether a node can be seen now: no ancestor hidden, screen on, not
/// locked, not asleep. Emitted at a node that asked with
/// [`WatchStats::watch_on_screen`], once at first and then on each change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OnScreen(pub(crate) bool);
impl Event for OnScreen {}

/// A stat a widget can watch: an event, emitted at the watching node,
/// read from one [`Source`].
pub(crate) trait Stat: Event + Copy {
    const SOURCE: Source;
}

impl Stat for CpuLoad {
    const SOURCE: Source = Source::Cpu;
}
impl Stat for DiskUsage {
    const SOURCE: Source = Source::Disk;
}
impl Stat for NetRate {
    const SOURCE: Source = Source::Net;
}

/// One reading of any source, on its way to the watchers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    Cpu(CpuLoad),
    Disk(DiskUsage),
    Net(NetRate),
}

impl Reading {
    fn source(self) -> Source {
        match self {
            Reading::Cpu(_) => Source::Cpu,
            Reading::Disk(_) => Source::Disk,
            Reading::Net(_) => Source::Net,
        }
    }
}

/// Watching stats from a widget's build.
pub(crate) trait WatchStats<W: Widget> {
    /// Call `handler` with each new `S` while `node` is on screen. Its
    /// source runs while any watcher of it is on screen, and stops when
    /// none is. The watch ends when `node` is removed.
    ///
    /// The first value comes once the source has one: at once for the
    /// disk, within a second or so for the CPU and network. Until then
    /// the widget shows what it built with.
    ///
    /// # Panics
    ///
    /// If [`install`] hasn't run.
    fn watch<S: Stat>(
        &mut self,
        node: impl Into<NodeId>,
        handler: impl FnMut(&mut Context<'_, W>, &S) + 'static,
    ) -> &mut Self;

    /// Call `handler` with [`OnScreen`] when `node` comes on or goes off
    /// screen, by the same test that starts and stops the stat sources:
    /// once after its first layout, then on each change. For widgets with
    /// work of their own, such as a timer, to pause while nobody can see
    /// them. Ends when `node` is removed.
    ///
    /// # Panics
    ///
    /// If [`install`] hasn't run.
    fn watch_on_screen(
        &mut self,
        node: impl Into<NodeId>,
        handler: impl FnMut(&mut Context<'_, W>, &OnScreen) + 'static,
    ) -> &mut Self;
}

impl<W: Widget> WatchStats<W> for Spawner<'_, W> {
    fn watch<S: Stat>(
        &mut self,
        node: impl Into<NodeId>,
        handler: impl FnMut(&mut Context<'_, W>, &S) + 'static,
    ) -> &mut Self {
        let node = node.into();
        self.on::<S>(node, handler);
        self.resource_mut::<hub::Stats>().watch(node, S::SOURCE);
        self
    }

    fn watch_on_screen(
        &mut self,
        node: impl Into<NodeId>,
        handler: impl FnMut(&mut Context<'_, W>, &OnScreen) + 'static,
    ) -> &mut Self {
        let node = node.into();
        self.on::<OnScreen>(node, handler);
        self.resource_mut::<hub::Stats>().view(node);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_load_rounds_and_clamps() {
        assert_eq!(CpuLoad::from_percent(61.5).percent(), 62);
        assert_eq!(CpuLoad::from_percent(-3.0).percent(), 0);
        assert_eq!(CpuLoad::from_percent(100.4).percent(), 100);
        assert_eq!(CpuLoad::from_percent(f32::NAN).percent(), 0);
    }
}
