//! Who watches what, whether they're on screen, and the one node whose
//! timer reads the sources they need.
//!
//! Two halves, split by what can reach them:
//! - [`Stats`], a resource: the watchers, the screen, sleep and lock
//!   gates, and the sources wanted. A widget's build adds to it, and
//!   systems keep it current.
//! - [`StatsHub`], a hidden node: the probes, the schedule and the timer.
//!   Timers belong to nodes, and only a handler can arm one, so systems
//!   tell it what changed with a [`Rearm`].

use std::time::{Duration, Instant};

use mecha_wayland::logind::PrepareForSleep;
use mecha_wayland::prelude::*;

use super::probe::Probes;
use super::schedule::{self, Schedule, wall_phase};
use super::{CpuLoad, DiskUsage, OnScreen, PerSource, Reading, Source};

/// Sets the stats up: the hub node under `parent`, the resource and the
/// systems that keep it current. Once per app; later calls do nothing.
/// Needs layout and timers installed.
pub(crate) fn install(app: &mut App, parent: NodeId) {
    if app.has_resource::<Stats>() {
        return;
    }
    let hub = app.spawn(parent, HubBuilder).id();
    app.insert_resource(Stats::new(hub));
    app.system(on_layout_done)
        .system(on_output_power)
        .system(on_sleep)
        .system(|app, _: &SessionLocked| refresh_wanted(app))
        .system(|app, _: &SessionLockFinished| refresh_wanted(app));
}

/// One node watching one source.
#[derive(Debug)]
struct Watcher {
    node: NodeId,
    source: Source,
    /// On screen when last looked at; it gets stats only then.
    shown: bool,
}

/// One node that wants to know whether it can be seen, and what it was
/// last told: `None` until the first look.
#[derive(Debug)]
struct Viewer {
    node: NodeId,
    shown: Option<bool>,
}

/// The watchers and what decides whether they can be seen.
pub(super) struct Stats {
    hub: NodeId,
    watchers: Vec<Watcher>,
    /// Nodes told [`OnScreen`] when they come on or go off screen.
    viewers: Vec<Viewer>,
    /// The sources an on-screen watcher needs: exactly what the hub runs.
    wanted: PerSource<bool>,
    /// Each output's power, as last reported.
    outputs: Vec<(WlOutput, bool)>,
    /// Between logind's "going to sleep" and "woke up".
    asleep: bool,
    /// A watcher was added since the watchers were last looked at.
    stale: bool,
    /// The last CPU and disk stats emitted, so an unchanged one isn't
    /// emitted again and a watcher coming on screen gets one at once.
    last_cpu: Option<CpuLoad>,
    last_disk: Option<DiskUsage>,
}
impl Resource for Stats {}

impl Stats {
    fn new(hub: NodeId) -> Self {
        Stats {
            hub,
            watchers: Vec::new(),
            viewers: Vec::new(),
            wanted: PerSource::default(),
            outputs: Vec::new(),
            asleep: false,
            stale: false,
            last_cpu: None,
            last_disk: None,
        }
    }

    pub(super) fn watch(&mut self, node: NodeId, source: Source) {
        self.watchers.push(Watcher {
            node,
            source,
            shown: false,
        });
        self.stale = true;
    }

    pub(super) fn view(&mut self, node: NodeId) {
        self.viewers.push(Viewer { node, shown: None });
        self.stale = true;
    }

    /// Every output known is off. None known (no power management) is on.
    fn dark(&self) -> bool {
        !self.outputs.is_empty() && self.outputs.iter().all(|&(_, on)| !on)
    }

    /// Whether `reading` is news: always for the network, whose every
    /// reading is a new sample; for the others, only when it changed.
    fn remember(&mut self, reading: Reading) -> bool {
        fn changed<T: PartialEq>(last: &mut Option<T>, new: T) -> bool {
            let news = last.as_ref() != Some(&new);
            *last = Some(new);
            news
        }
        match reading {
            Reading::Cpu(v) => changed(&mut self.last_cpu, v),
            Reading::Disk(v) => changed(&mut self.last_disk, v),
            Reading::Net(_) => true,
        }
    }

    /// The on-screen watchers of `source`.
    fn shown(&self, source: Source) -> Vec<NodeId> {
        self.watchers
            .iter()
            .filter(|w| w.shown && w.source == source)
            .map(|w| w.node)
            .collect()
    }
}

/// The session is locked or locking: the lock screen covers home.
fn locked(app: &App) -> bool {
    app.has_resource::<SessionLock>()
        && app.resource::<SessionLock>().state() != LockState::Unlocked
}

/// No ancestor of `node`, nor `node`, is hidden. A few dozen lookups.
fn on_screen(app: &App, node: NodeId) -> bool {
    std::iter::once(node).chain(app.ancestors(node)).all(|n| {
        app.component::<LayoutStyle>(n)
            .is_none_or(|style| style.display != Display::Hidden)
    })
}

/// Look at every watcher again: drop the removed, note who is on screen,
/// and tell the hub if the sources wanted changed. A watcher just come on
/// screen gets the last CPU or disk stat at once.
fn refresh_wanted(app: &mut App) {
    let awake = {
        let stats = app.resource::<Stats>();
        !stats.asleep && !stats.dark()
    } && !locked(app);

    let mut watchers = std::mem::take(&mut app.resource_mut::<Stats>().watchers);
    watchers.retain(|w| app.is_live(w.node));
    let mut wanted = PerSource::<bool>::default();
    let mut arrived = Vec::new();
    for w in &mut watchers {
        let shown = awake && on_screen(app, w.node);
        if shown && !w.shown {
            arrived.push((w.node, w.source));
        }
        w.shown = shown;
        wanted[w.source] |= shown;
    }

    let mut viewers = std::mem::take(&mut app.resource_mut::<Stats>().viewers);
    viewers.retain(|v| app.is_live(v.node));
    let mut told = Vec::new();
    for v in &mut viewers {
        let shown = awake && on_screen(app, v.node);
        if v.shown != Some(shown) {
            v.shown = Some(shown);
            told.push((v.node, shown));
        }
    }

    let (hub, changed, last_cpu, last_disk) = {
        let mut stats = app.resource_mut::<Stats>();
        stats.watchers = watchers;
        stats.viewers = viewers;
        stats.stale = false;
        let changed = stats.wanted != wanted;
        stats.wanted = wanted;
        (stats.hub, changed, stats.last_cpu, stats.last_disk)
    };
    if changed {
        app.emit(Rearm, hub);
    }
    for (node, source) in arrived {
        match source {
            Source::Cpu => last_cpu.map(|v| app.emit(v, node)),
            Source::Disk => last_disk.map(|v| app.emit(v, node)),
            Source::Net => None,
        };
    }
    for (node, shown) in told {
        app.emit(OnScreen(shown), node);
    }
}

/// Anything shown or hidden, added or removed, re-lays out: look then.
/// Cheap otherwise, as it runs every tick.
fn on_layout_done(app: &mut App, e: &LayoutDone) {
    if e.recomputed() || app.resource::<Stats>().stale {
        refresh_wanted(app);
    }
}

fn on_output_power(app: &mut App, e: &OutputPowerChanged) {
    {
        let mut stats = app.resource_mut::<Stats>();
        match stats.outputs.iter_mut().find(|(o, _)| *o == e.output) {
            Some((_, on)) => *on = e.on,
            None => stats.outputs.push((e.output, e.on)),
        }
    }
    refresh_wanted(app);
}

/// Stop for sleep. Waking restarts the sources, which takes fresh
/// baselines: monotonic time doesn't count the time asleep, so a delta
/// across it would show as a spike.
fn on_sleep(app: &mut App, e: &PrepareForSleep) {
    app.resource_mut::<Stats>().asleep = e.0;
    refresh_wanted(app);
}

/// The sources wanted changed: start and stop to match.
struct Rearm;
impl Event for Rearm {}

/// Reads the sources on its timer and emits to the watchers. Hidden, so
/// it takes no space and draws nothing.
struct StatsHub {
    probes: Probes,
    schedule: Schedule,
    timer: TimerId,
}

struct HubBuilder;

impl Build for HubBuilder {
    type Widget = StatsHub;
}

impl Widget for StatsHub {
    type Builder = HubBuilder;

    fn build(_: HubBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        if let Some(mut style) = s.component_mut::<LayoutStyle>(me) {
            style.display = Display::Hidden;
        }
        // Stopped until a source starts; `arm` sets its duration.
        let timer = s.add_timeout(Duration::from_secs(1), on_timeout);
        s.on::<Rearm>(me, on_rearm);
        StatsHub {
            // The disk widget reports the filesystem holding the user's data.
            probes: Probes::new(std::env::home_dir()),
            schedule: Schedule::default(),
            timer,
        }
    }
}

/// Start the sources newly wanted and stop the rest. A source read whole
/// (the disk) is read now, so its widget fills in at once.
fn on_rearm(ctx: &mut Context<'_, StatsHub>, _: &Rearm) {
    let wanted = ctx.resource::<Stats>().wanted;
    let (now, phase) = (Instant::now(), wall_phase());
    let mut readings = Vec::new();
    let hub = ctx.me();
    for source in Source::ALL {
        let running = hub.schedule.is_running(source);
        if wanted[source] == running {
            continue;
        }
        if running {
            hub.schedule.stop(source);
            continue;
        }
        if !hub.probes.start(source, now) {
            continue;
        }
        let warmup = Probes::warmup(source);
        let first = if warmup.is_zero() {
            readings.extend(hub.probes.read(source, now));
            schedule::after_read(source)
        } else {
            warmup
        };
        hub.schedule.start(source, now, phase, first);
    }
    for reading in readings {
        deliver(ctx, reading);
    }
    arm(ctx, now);
}

/// Read every source due and re-arm for the next.
fn on_timeout(ctx: &mut Context<'_, StatsHub>, _: &Timeout) {
    let (now, phase) = (Instant::now(), wall_phase());
    let hub = ctx.me();
    let due = hub.schedule.take_due(now, phase);
    let readings: Vec<Reading> = Source::ALL
        .into_iter()
        .filter(|&source| due[source])
        .filter_map(|source| hub.probes.read(source, now))
        .collect();
    for reading in readings {
        deliver(ctx, reading);
    }
    arm(ctx, now);
}

/// Emit `reading` to its on-screen watchers, if it is news.
fn deliver(ctx: &mut Context<'_, StatsHub>, reading: Reading) {
    let targets = {
        let mut stats = ctx.resource_mut::<Stats>();
        if !stats.remember(reading) {
            return;
        }
        stats.shown(reading.source())
    };
    if targets.is_empty() {
        return;
    }
    match reading {
        Reading::Cpu(v) => ctx.emit(v, targets),
        Reading::Disk(v) => ctx.emit(v, targets),
        Reading::Net(v) => ctx.emit(v, targets),
    }
}

/// Arm the timer for the earliest deadline, or stop it when nothing runs.
fn arm(ctx: &mut Context<'_, StatsHub>, now: Instant) {
    let (timer, next) = {
        let hub = ctx.me();
        (hub.timer, hub.schedule.next())
    };
    match next {
        Some(at) => ctx.start_timer_for(
            timer,
            at.saturating_duration_since(now)
                .max(Duration::from_millis(1)),
        ),
        None => ctx.cancel_timer(timer),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::WatchStats;

    /// A node watching the CPU and the disk, and what it was sent.
    struct Watching {
        cpu: Vec<CpuLoad>,
        seen: Vec<bool>,
    }
    struct WatchingBuilder;
    impl Build for WatchingBuilder {
        type Widget = Watching;
    }
    impl Widget for Watching {
        type Builder = WatchingBuilder;
        fn build(_: WatchingBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
            s.watch(me, |ctx, load: &CpuLoad| ctx.me().cpu.push(*load))
                .watch(me, |_, _: &DiskUsage| {})
                .watch_on_screen(me, |ctx, e| ctx.me().seen.push(e.0));
            Watching {
                cpu: Vec::new(),
                seen: Vec::new(),
            }
        }
    }

    struct Ui {
        app: App,
        /// The watcher's parent: hide it to take the watcher off screen.
        page: NodeId,
        watcher: NodeId,
        hub: NodeId,
    }

    impl Ui {
        fn new() -> Self {
            let mut app = App::new();
            app.add_module(LayoutModule)
                .add_module(PaintModule)
                .add_module(WindowModule)
                .init_resource::<Timers>();
            let root = app.root();
            let window = app
                .spawn(
                    root,
                    window().layout(LayoutStyle::default().size(px(100.0), px(100.0))),
                )
                .id();
            install(&mut app, window);
            let page = app.spawn(window, div()).id();
            let watcher = app.spawn(page, WatchingBuilder).id();
            let hub = app.resource::<Stats>().hub;
            app.tick();
            Ui {
                app,
                page,
                watcher,
                hub,
            }
        }

        fn wanted(&self) -> PerSource<bool> {
            self.app.resource::<Stats>().wanted
        }

        fn timer_running(&self) -> bool {
            let timer = self.app.widget::<StatsHub>(self.hub).unwrap().timer;
            self.app.resource::<Timers>().is_running(timer)
        }

        fn set_page_display(&mut self, display: Display) {
            self.app
                .component_mut::<LayoutStyle>(self.page)
                .unwrap()
                .display = display;
            self.app.tick();
        }
    }

    #[test]
    fn on_screen_watchers_start_their_sources_only() {
        let ui = Ui::new();
        let wanted = ui.wanted();
        assert!(wanted[Source::Cpu] && wanted[Source::Disk]);
        assert!(!wanted[Source::Net], "nobody watches the network");
        assert!(ui.timer_running());
    }

    #[test]
    fn hiding_an_ancestor_stops_the_timer() {
        let mut ui = Ui::new();
        ui.set_page_display(Display::Hidden);
        assert_eq!(ui.wanted(), PerSource::default());
        assert!(!ui.timer_running());

        ui.set_page_display(Display::Flex);
        assert!(ui.wanted()[Source::Cpu]);
        assert!(ui.timer_running());
    }

    #[test]
    fn sleep_stops_everything_until_wake() {
        let mut ui = Ui::new();
        ui.app.signal(PrepareForSleep(true));
        ui.app.tick();
        assert_eq!(ui.wanted(), PerSource::default());
        assert!(!ui.timer_running());

        ui.app.signal(PrepareForSleep(false));
        ui.app.tick();
        assert!(ui.wanted()[Source::Cpu]);
        assert!(ui.timer_running());
    }

    #[test]
    fn removed_watchers_are_forgotten() {
        let mut ui = Ui::new();
        ui.app.remove(ui.watcher);
        ui.app.tick();
        assert!(ui.app.resource::<Stats>().watchers.is_empty());
        assert!(!ui.timer_running());
    }

    #[test]
    fn a_watcher_back_on_screen_gets_the_last_load_at_once() {
        let mut ui = Ui::new();
        let load = CpuLoad::from_percent(42.0);
        ui.app.resource_mut::<Stats>().last_cpu = Some(load);
        ui.set_page_display(Display::Hidden);
        ui.set_page_display(Display::Flex);
        let sent = &ui.app.widget::<Watching>(ui.watcher).unwrap().cpu;
        assert_eq!(sent.last(), Some(&load));
    }

    #[test]
    fn viewers_hear_each_change_once() {
        let mut ui = Ui::new();
        let seen = |ui: &Ui| ui.app.widget::<Watching>(ui.watcher).unwrap().seen.clone();
        assert_eq!(seen(&ui), [true]);

        ui.set_page_display(Display::Hidden);
        ui.set_page_display(Display::Hidden);
        assert_eq!(seen(&ui), [true, false]);

        ui.app.signal(PrepareForSleep(true));
        ui.app.tick();
        ui.set_page_display(Display::Flex);
        assert_eq!(seen(&ui), [true, false], "asleep is still off screen");

        ui.app.signal(PrepareForSleep(false));
        ui.app.tick();
        assert_eq!(seen(&ui), [true, false, true]);
    }
}
