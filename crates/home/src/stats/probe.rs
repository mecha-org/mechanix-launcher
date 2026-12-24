//! The readers behind each [`Source`]: the CPU over `sysinfo`, the network
//! from `/proc` files, the disk through `statvfs`. The only file that names
//! a sysinfo type: everything leaves here as a [`Reading`].
//!
//! Each probe is built the first time its source starts and kept after it
//! stops. Starting takes the baseline a delta source measures against, so
//! the first reading after a pause (screen off, sleep, the page hidden)
//! never spans the pause.
//!
//! What a read costs, on Linux:
//! - CPU: one read of `/proc/stat`, parsed one line per core.
//! - Network: reads of `/proc/net/dev`, `/proc/net/route` and
//!   `/proc/net/ipv6_route`, once a second.
//! - Disk: one `statvfs` of the home directory, once a minute.
//!
//! Every read is traced at `trace` level with its duration, for measuring
//! on the device: `RUST_LOG=home::stats=trace`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysinfo::{MINIMUM_CPU_UPDATE_INTERVAL, System};

use super::{CpuLoad, DiskUsage, NetRate, Reading, Source};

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

/// What the device sends and receives over its ways out: the interfaces
/// carrying a default route. Not the links it serves, such as a USB
/// gadget or a hotspot, whose forwarded traffic the uplink carries too,
/// nor loopback. Behind a VPN the tunnel is the way out, so its traffic
/// counts once rather than again inside the uplink.
struct NetProbe {
    /// Bytes received plus sent per interface, at the last read.
    last: HashMap<String, u64>,
    /// When the counters were last read, to divide by the time that
    /// really passed rather than the nominal period.
    when: Instant,
}

impl NetProbe {
    fn new() -> Option<Self> {
        interface_bytes().map(|last| NetProbe {
            last,
            when: Instant::now(),
        })
    }

    /// Read the counters, so the next read's deltas start here.
    fn baseline(&mut self, now: Instant) {
        if let Some(bytes) = interface_bytes() {
            self.last = bytes;
        }
        self.when = now;
    }

    fn read(&mut self, now: Instant) -> Option<NetRate> {
        let bytes = interface_bytes()?;
        // An interface new since the last read has no delta yet, and one
        // whose counters went back (re-created) gives zero: neither shows
        // as a spike.
        let moved = uplinks()
            .iter()
            .filter_map(|name| Some(bytes.get(name)?.saturating_sub(*self.last.get(name)?)))
            .fold(0u64, u64::saturating_add);
        let span = now.saturating_duration_since(self.when);
        self.last = bytes;
        self.when = now;
        per_second(moved, span)
    }
}

/// Every interface's bytes received plus sent, from `/proc/net/dev`.
fn interface_bytes() -> Option<HashMap<String, u64>> {
    std::fs::read_to_string("/proc/net/dev")
        .inspect_err(|err| tracing::warn!(%err, "network rates unavailable"))
        .ok()
        .map(|dev| parse_dev(&dev))
}

/// `/proc/net/dev`: two header lines, then `name: ` and eight receive
/// counters, bytes first, then the send counters, bytes first.
fn parse_dev(dev: &str) -> HashMap<String, u64> {
    dev.lines()
        .skip(2)
        .filter_map(|line| {
            let (name, counters) = line.split_once(':')?;
            let mut counters = counters.split_ascii_whitespace().map(str::parse::<u64>);
            let received = counters.next()?.ok()?;
            let sent = counters.nth(7)?.ok()?;
            Some((name.trim().to_owned(), received.saturating_add(sent)))
        })
        .collect()
}

/// The interfaces of the lowest-metric IPv4 and IPv6 default routes.
fn uplinks() -> Vec<String> {
    let read = |path| std::fs::read_to_string(path).unwrap_or_default();
    let v4 = read("/proc/net/route");
    let v6 = read("/proc/net/ipv6_route");
    let mut names: Vec<String> = Vec::new();
    for name in [default_v4(&v4), default_v6(&v6)].into_iter().flatten() {
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }
    names
}

/// Route flags: usable, and refused (an unreachable route).
const RTF_UP: u32 = 0x0001;
const RTF_REJECT: u32 = 0x0200;

/// A route traffic can take: up, and not one that refuses it.
fn usable(flags: u32) -> bool {
    flags & RTF_UP != 0 && flags & RTF_REJECT == 0
}

/// `/proc/net/route`: a header line, then `Iface Destination Gateway Flags
/// RefCnt Use Metric Mask …`, addresses and flags in hex, the metric in
/// decimal. A default route has destination and mask zero.
fn default_v4(routes: &str) -> Option<&str> {
    routes
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_ascii_whitespace().collect();
            let [dev, dest, _, flags, _, _, metric, mask, ..] = fields[..] else {
                return None;
            };
            let default = dest == "00000000" && mask == "00000000";
            (default && usable(u32::from_str_radix(flags, 16).ok()?))
                .then_some((metric.parse::<u32>().ok()?, dev))
        })
        .min_by_key(|&(metric, _)| metric)
        .map(|(_, dev)| dev)
}

/// `/proc/net/ipv6_route`: `destination prefix_length source
/// source_prefix_length next_hop metric refcount use flags device`, all
/// hex. A default route is `::/0`; the kernel keeps refused ones on `lo`.
fn default_v6(routes: &str) -> Option<&str> {
    routes
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_ascii_whitespace().collect();
            let [dest, prefix, _, _, _, metric, _, _, flags, dev] = fields[..] else {
                return None;
            };
            let default = dest.bytes().all(|b| b == b'0') && prefix == "00" && dev != "lo";
            (default && usable(u32::from_str_radix(flags, 16).ok()?))
                .then_some((u32::from_str_radix(metric, 16).ok()?, dev))
        })
        .min_by_key(|&(metric, _)| metric)
        .map(|(_, dev)| dev)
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
    fn dev_counters_are_received_plus_sent() {
        let dev = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo:    5000      50    0    0    0     0          0         0     5000      50    0    0    0     0       0          0
 mlan0: 1000000    900    0    0    0     0          0         0   200000     700    0    0    0     0       0          0
  usb0:     300      3    0    0    0     0          0         0      400       4    0    0    0     0       0          0
";
        let bytes = parse_dev(dev);
        assert_eq!(bytes["mlan0"], 1_200_000);
        assert_eq!(bytes["usb0"], 700);
        assert_eq!(bytes["lo"], 10_000);
    }

    #[test]
    fn the_lowest_metric_default_route_is_the_way_out() {
        // The Comet: Wi-Fi with the default route, the USB gadget with a
        // link route only.
        let comet = "\
Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT
mlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0
usb0\t002A10AC\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0
";
        assert_eq!(default_v4(comet), Some("mlan0"));
        // Behind a VPN, the tunnel's default route wins on metric.
        let vpn = "\
Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT
mlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0
tun0\t00000000\t00000000\t0001\t0\t0\t50\t00000000\t0\t0\t0
";
        assert_eq!(default_v4(vpn), Some("tun0"));
        assert_eq!(default_v4("Iface\tDestination\n"), None);
    }

    #[test]
    fn refused_ipv6_defaults_on_lo_are_not_a_way_out() {
        let routes = "\
00000000000000000000000000000000 00 00000000000000000000000000000000 00 00000000000000000000000000000000 ffffffff 00000001 00000000 00200200       lo
fe800000000000000000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000100 00000001 00000000 00000001    mlan0
00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000258 00000001 00000000 00450003    mlan0
";
        assert_eq!(default_v6(routes), Some("mlan0"));
        assert_eq!(default_v6(routes.lines().next().unwrap()), None);
    }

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
