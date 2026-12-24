//! The readers behind each [`Source`]: CPU and network over `sysinfo`, the
//! disk through `statvfs`. The only file that names a sysinfo type:
//! everything leaves here as a [`Reading`], so swapping a probe for raw
//! `/proc` or `/sys` parsing touches nothing else.
//!
//! Each probe is built the first time its source starts and kept after it
//! stops. Starting takes the baseline a delta source measures against, so
//! the first reading after a pause (screen off, sleep, the page hidden)
//! never spans the pause.
//!
//! What a read costs, on Linux:
//! - CPU: one read of `/proc/stat`, parsed one line per core.
//! - Network: a `read_dir` of `/sys/class/net`, nine small sysfs reads per
//!   interface, and one `getifaddrs` netlink dump. The heaviest of the
//!   three and read every second, so it is the one to replace with two
//!   `pread`s per interface if the board's traces say so.
//! - Disk: one `statvfs` of the home directory, once a minute.
//!
//! Every read is traced at `trace` level with its duration, for measuring
//! on the device: `RUST_LOG=home::stats=trace`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysinfo::{MINIMUM_CPU_UPDATE_INTERVAL, Networks, System};

use super::{CpuLoad, DiskUsage, NetRate, Reading, Source};

/// The loopback interface: traffic that never leaves the device.
const LOOPBACK: &str = "lo";

/// A rate over less than this is mostly timer jitter.
const MIN_RATE_SPAN: Duration = Duration::from_millis(100);

/// One probe per source; the CPU and network ones built on first use.
pub(super) struct Probes {
    cpu: Option<CpuProbe>,
    /// A path on the filesystem the disk source reports.
    disk: Option<PathBuf>,
    net: Option<NetProbe>,
}

impl Probes {
    /// `disk` is a path on the filesystem the disk source reports; `None`
    /// leaves that source unavailable.
    pub(super) fn new(disk: Option<PathBuf>) -> Self {
        Probes {
            cpu: None,
            disk,
            net: None,
        }
    }

    /// How long after starting `source` its first read means anything.
    /// Zero for a source read whole (the disk), which the hub reads at
    /// once.
    pub(super) fn warmup(source: Source) -> Duration {
        match source {
            // sysinfo ignores a CPU refresh sooner than this after the
            // last, and a rate over less time is mostly noise.
            Source::Cpu | Source::Net => MINIMUM_CPU_UPDATE_INTERVAL,
            Source::Disk => Duration::ZERO,
        }
    }

    /// Start `source`: build its probe if need be and take the baseline
    /// that later reads are measured against. `false` if the source is
    /// unavailable, which is logged.
    pub(super) fn start(&mut self, source: Source, now: Instant) -> bool {
        let started = match source {
            Source::Cpu => start(&mut self.cpu, CpuProbe::new, CpuProbe::baseline),
            Source::Net => start(&mut self.net, NetProbe::new, |p| p.baseline(now)),
            Source::Disk => self.disk.is_some(),
        };
        if !started {
            tracing::warn!(?source, "system stats source unavailable");
        }
        started
    }

    /// One reading of `source`, taken at `now`. `None` if it isn't
    /// running or the read failed.
    pub(super) fn read(&mut self, source: Source, now: Instant) -> Option<Reading> {
        let began = Instant::now();
        let reading = match source {
            Source::Cpu => self.cpu.as_mut().map(|p| Reading::Cpu(p.read())),
            Source::Disk => self.disk.as_deref().and_then(disk_usage).map(Reading::Disk),
            Source::Net => self
                .net
                .as_mut()
                .and_then(|p| p.read(now))
                .map(Reading::Net),
        };
        tracing::trace!(?source, elapsed = ?began.elapsed(), ?reading, "read");
        reading
    }
}

/// Build `probe` if absent, then take its baseline.
fn start<P>(probe: &mut Option<P>, new: fn() -> Option<P>, baseline: impl FnOnce(&mut P)) -> bool {
    if probe.is_none() {
        *probe = new();
    }
    probe.as_mut().map(baseline).is_some()
}

/// Overall CPU use: the busy share of all cores' time since the last read.
struct CpuProbe(System);

impl CpuProbe {
    /// Empty: no processes, memory or components, only what the CPU
    /// refreshes fill in.
    fn new() -> Option<Self> {
        System::new()
            .inspect_err(|err| tracing::warn!(%err, "cpu usage unavailable"))
            .ok()
            .map(Self)
    }

    fn baseline(&mut self) {
        self.0.refresh_cpu_usage();
    }

    fn read(&mut self) -> CpuLoad {
        self.0.refresh_cpu_usage();
        CpuLoad::from_percent(self.0.global_cpu_usage())
    }
}

/// Bytes moved across every interface but loopback, per second.
struct NetProbe {
    networks: Networks,
    /// When the counters were last read, to divide by the time that
    /// really passed rather than the nominal period.
    last: Instant,
}

impl NetProbe {
    fn new() -> Option<Self> {
        Networks::new()
            .inspect_err(|err| tracing::warn!(%err, "network rates unavailable"))
            .ok()
            .map(|networks| NetProbe {
                networks,
                last: Instant::now(),
            })
    }

    /// Read the counters, so the next read's deltas start here.
    fn baseline(&mut self, now: Instant) {
        self.networks.refresh(true);
        self.last = now;
    }

    fn read(&mut self, now: Instant) -> Option<NetRate> {
        // `true` forgets interfaces that went away; one that appears
        // starts with a zero delta, so neither shows as a spike.
        self.networks.refresh(true);
        let span = now.saturating_duration_since(self.last);
        self.last = now;
        let bytes = self
            .networks
            .iter()
            .filter(|(name, _)| *name != LOOPBACK)
            .map(|(_, data)| data.received().saturating_add(data.transmitted()))
            .fold(0u64, u64::saturating_add);
        per_second(bytes, span)
    }
}

/// `bytes` moved over `span`, as a rate; `None` over too short a span.
fn per_second(bytes: u64, span: Duration) -> Option<NetRate> {
    (span >= MIN_RATE_SPAN).then(|| NetRate((bytes as f64 / span.as_secs_f64()).round() as u64))
}

/// The space of the filesystem holding `path`. `statvfs` asks the kernel
/// which one that is on every read, so symlinks, bind mounts and remounts
/// need nothing here.
///
/// Used is total less *available*: `f_bavail`, what the user can still
/// write. Blocks reserved for root count as used.
fn disk_usage(path: &Path) -> Option<DiskUsage> {
    let stat = rustix::fs::statvfs(path)
        .inspect_err(|err| tracing::warn!(?path, %err, "disk usage unavailable"))
        .ok()?;
    let total = stat.f_blocks.saturating_mul(stat.f_frsize);
    let available = stat.f_bavail.saturating_mul(stat.f_frsize);
    (total > 0).then(|| DiskUsage {
        used: total.saturating_sub(available),
        total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_divide_by_the_real_span() {
        let ms = Duration::from_millis;
        assert_eq!(per_second(1_000, ms(1_000)), Some(NetRate(1_000)));
        // A late timer: 1.25 s of traffic is not a 1 s rate.
        assert_eq!(per_second(1_250, ms(1_250)), Some(NetRate(1_000)));
        assert_eq!(per_second(1_000, ms(10)), None);
    }

    /// Reads the host's real counters. Proves the sysinfo calls work on
    /// this kernel, not their values.
    #[test]
    fn probes_read_the_host() {
        let t0 = Instant::now();
        let mut probes = Probes::new(std::env::home_dir());
        for source in Source::ALL {
            assert!(probes.start(source, t0), "{source:?} starts");
        }
        let Some(Reading::Disk(disk)) = probes.read(Source::Disk, t0) else {
            panic!("the disk reads at once");
        };
        assert!(disk.total > 0 && disk.used <= disk.total);

        std::thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL);
        let now = Instant::now();
        assert!(matches!(
            probes.read(Source::Cpu, now),
            Some(Reading::Cpu(_))
        ));
        assert!(matches!(
            probes.read(Source::Net, now),
            Some(Reading::Net(_))
        ));
    }
}
