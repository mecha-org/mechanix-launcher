//! systemd unit names: the unit a process runs in, the app a unit is for,
//! and the escaping both ways.

use std::fmt::Write;

/// Ancestor wrapper process names that an app's desktop entry commonly runs
/// before launching its real binary without `exec`.
const WRAPPERS: &[&str] = &["sh", "dash", "bash", "ash", "env", "bwrap", "flatpak"];

/// Maximum parent hops while walking out of wrapper processes in a unit.
const MAX_HOPS: usize = 16;

/// The app id of `pid`'s own app unit (see [`app_unit`]).
pub(crate) fn scope_app_id(pid: u32) -> Option<String> {
    unit_app_id(&app_unit(pid)?)
}

/// The systemd unit `pid` runs in, when that is an app's own unit (see
/// [`unit_app_id`]) and `pid` is what the unit was started for: a process
/// with no controlling terminal whose parent (or non-wrapper ancestor chain)
/// runs outside the unit. Then the unit says what app it is, and ending the
/// unit ends that app and nothing else. A process started from a terminal
/// (has a controlling PTY) or spawned by another GUI app inside the unit is
/// in it only by inheritance: the unit isn't its own.
pub fn app_unit(pid: u32) -> Option<String> {
    let unit = unit_of(pid).filter(|unit| unit_app_id(unit).is_some())?;
    started_for(&unit, pid, &proc_info).then_some(unit)
}

/// Process fields read from `/proc/<pid>/stat` and `/proc/<pid>/cgroup`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProcInfo {
    comm: String,
    /// `/proc/<pid>/exe` basename, when readable: a binfmt_script wrapper's
    /// interpreter is here even when `comm` is the script's name.
    exe: Option<String>,
    ppid: Option<u32>,
    has_tty: bool,
    unit: Option<String>,
}

/// Whether `pid`, running in `unit`, is what `unit` was started for.
///
/// - A process with a controlling terminal (`has_tty`) was started from a
///   terminal (even if backgrounded in a subshell): never the terminal's own
///   unit.
/// - Otherwise, walk up while the parent runs in the same `unit` and is a
///   non-`exec` shell/wrapper process (`WRAPPERS`); reaching a parent outside
///   `unit` (or gone/unreadable) means `pid` is what the unit started.
fn started_for(unit: &str, pid: u32, info: &dyn Fn(u32) -> Option<ProcInfo>) -> bool {
    let Some(first) = info(pid) else {
        return true;
    };
    if first.has_tty {
        return false;
    }
    let mut parent = first.ppid;
    for _ in 0..MAX_HOPS {
        let Some(ppid) = parent else {
            return true;
        };
        let Some(p) = info(ppid) else {
            return true;
        };
        if p.unit.as_deref() != Some(unit) {
            return true;
        }
        if p.has_tty || !is_wrapper(&p) {
            return false;
        }
        parent = p.ppid;
    }
    false
}

/// Whether `p` is a shell/tool wrapper that starts an app without `exec`.
/// A binfmt_script process may report the script's name in `comm` and the
/// interpreter in `exe`, so both count.
fn is_wrapper(p: &ProcInfo) -> bool {
    WRAPPERS.contains(&p.comm.as_str())
        || p.exe.as_deref().is_some_and(|exe| WRAPPERS.contains(&exe))
}

fn proc_info(pid: u32) -> Option<ProcInfo> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (comm, ppid, has_tty) = parse_stat(&stat)?;
    let exe = std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        });
    Some(ProcInfo {
        comm,
        exe,
        ppid,
        has_tty,
        unit: unit_of(pid),
    })
}

/// Parse `(comm, ppid, has_tty)` from `/proc/<pid>/stat`.
/// `comm` is inside parentheses and may contain spaces or `)`, so split at
/// the last `") "`. After it: state (0), ppid (1), pgrp (2), session (3),
/// tty_nr (4).
fn parse_stat(stat: &str) -> Option<(String, Option<u32>, bool)> {
    let open = stat.find('(')?;
    let (before, after) = stat.rsplit_once(") ")?;
    let comm = before.get(open + 1..)?.to_owned();
    let mut fields = after.split_whitespace();
    let _state = fields.next()?;
    let ppid = fields.next()?.parse::<u32>().ok().filter(|&p| p != 0);
    let _pgrp = fields.next()?;
    let _session = fields.next()?;
    let tty_nr: i32 = fields.next()?.parse().ok()?;
    Some((comm, ppid, tty_nr != 0))
}

/// The last part of `pid`'s cgroup path: its unit, if systemd made it.
pub fn unit_of(pid: u32) -> Option<String> {
    let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::"))?;
    Some(path.rsplit('/').next()?.to_owned())
}

/// The app id in an app's unit name, as freedesktop names them and the
/// portals read them: `app[-<launcher>]-<id>-<random>.scope`, or
/// `app[-<launcher>]-<id>[@<random>|-autostart].service`. The id's own
/// dashes are escaped (`\x2d`), so a dash ends it.
///
/// Also the units dbus-broker starts an activated app in,
/// `dbus-<its own connection>-<bus name>@<n>.service`: an app that takes
/// D-Bus activation has its desktop id as its bus name.
pub fn unit_app_id(unit: &str) -> Option<String> {
    let id = if let Some(rest) = unit.strip_prefix("dbus-:") {
        let (_connection, named) = rest.strip_suffix(".service")?.split_once('-')?;
        named.split_once('@')?.0
    } else {
        let rest = unit.strip_prefix("app-")?;
        let named = if let Some(scope) = rest.strip_suffix(".scope") {
            scope.rsplit_once('-')?.0
        } else {
            let service = rest.strip_suffix(".service")?;
            let service = service.split_once('@').map_or(service, |(id, _)| id);
            service.strip_suffix("-autostart").unwrap_or(service)
        };
        // The launcher, when there is one, is a plain word.
        match named.split_once('-') {
            Some((launcher, id)) if launcher.chars().all(|c| c.is_ascii_alphanumeric()) => id,
            _ => named,
        }
    };
    unescape_unit(id).filter(|id| !id.is_empty())
}

/// `s` escaped as systemd escapes a unit name's parts: anything but ASCII
/// letters, digits, `_`, `.` and `:` as `\xNN` (so `-` is `\x2d`).
pub fn escape_unit(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"_.:".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "\\x{b:02x}");
        }
    }
    out
}

/// Undo systemd's `\xNN` escaping of a unit name.
fn unescape_unit(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find("\\x") {
        out.extend_from_slice(&rest.as_bytes()[..at]);
        let hex = rest.get(at + 2..at + 4)?;
        out.push(u8::from_str_radix(hex, 16).ok()?);
        rest = &rest[at + 4..];
    }
    out.extend_from_slice(rest.as_bytes());
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn unit_names_give_the_app_id() {
        let cases = [
            (
                "app-mechanix-org.gnome.Nautilus-0123456789abcdef.scope",
                Some("org.gnome.Nautilus"),
            ),
            (
                "app-gnome-org.gnome.Evolution\\x2dalarm\\x2dnotify-2437.scope",
                Some("org.gnome.Evolution-alarm-notify"),
            ),
            ("app-firefox-1234.scope", Some("firefox")),
            ("app-org.kde.dolphin@a1b2.service", Some("org.kde.dolphin")),
            ("app-gnome-foo-autostart.service", Some("foo")),
            (
                "dbus-:1.3-org.gnome.Loupe@0.service",
                Some("org.gnome.Loupe"),
            ),
            (
                "dbus-:1.3-org.example.foo\\x2dbar@12.service",
                Some("org.example.foo-bar"),
            ),
            ("dbus-broker.service", None),
            ("mechanix-shell.service", None),
            ("session-2.scope", None),
        ];
        for (unit, want) in cases {
            assert_eq!(unit_app_id(unit).as_deref(), want, "{unit}");
        }
    }

    #[test]
    fn stat_parses_comm_with_spaces_and_parens() {
        let line = "42 (Web Content (1)) S 10 42 42 34816 42 0";
        assert_eq!(
            parse_stat(line),
            Some(("Web Content (1)".into(), Some(10), true))
        );
        let no_tty = "99 (firefox-bin) S 1 99 99 0 -1 0";
        assert_eq!(
            parse_stat(no_tty),
            Some(("firefox-bin".into(), Some(1), false))
        );
    }

    /// What started a unit (including via a non-`exec` shell wrapper) counts;
    /// commands run in a terminal or spawned by another GUI app don't.
    #[test]
    fn only_what_a_unit_was_started_for_is_its_app() {
        let alacritty = "app-mechanix-Alacritty@a1b2.service";
        let firefox = "app-mechanix-firefox@c3d4.service";
        let music = "app-mechanix-org.mechanix.music-0123456789abcdef.scope";
        let nautilus = "app-mechanix-org.gnome.Nautilus@e5f6.service";

        let procs: HashMap<u32, ProcInfo> = [
            // systemd --user
            (
                10,
                ProcInfo {
                    comm: "systemd".into(),
                    ppid: Some(1),
                    has_tty: false,
                    exe: None,
                    unit: Some("init.scope".into()),
                },
            ),
            // dbus-daemon
            (
                20,
                ProcInfo {
                    comm: "dbus-daemon".into(),
                    ppid: Some(10),
                    has_tty: false,
                    exe: None,
                    unit: Some("dbus.service".into()),
                },
            ),
            // Adopted D-Bus-activated scope (16-hex random suffix, not a PID).
            (
                1200,
                ProcInfo {
                    comm: "music".into(),
                    ppid: Some(20),
                    has_tty: false,
                    exe: None,
                    unit: Some(music.into()),
                },
            ),
            // Terminal itself (no controlling PTY) vs shell + GUI child (on PTY).
            (
                900,
                ProcInfo {
                    comm: "alacritty".into(),
                    ppid: Some(10),
                    has_tty: false,
                    exe: None,
                    unit: Some(alacritty.into()),
                },
            ),
            (
                901,
                ProcInfo {
                    comm: "bash".into(),
                    ppid: Some(900),
                    has_tty: true,
                    exe: None,
                    unit: Some(alacritty.into()),
                },
            ),
            (
                902,
                ProcInfo {
                    comm: "python3".into(),
                    ppid: Some(901),
                    has_tty: true,
                    exe: None,
                    unit: Some(alacritty.into()),
                },
            ),
            // Backgrounded subshell child from terminal (reparented to systemd, still has PTY).
            (
                903,
                ProcInfo {
                    comm: "python3".into(),
                    ppid: Some(10),
                    has_tty: true,
                    exe: None,
                    unit: Some(alacritty.into()),
                },
            ),
            // Non-exec wrapper script launching the real binary (no PTY).
            (
                1400,
                ProcInfo {
                    comm: "sh".into(),
                    ppid: Some(10),
                    has_tty: false,
                    exe: None,
                    unit: Some(firefox.into()),
                },
            ),
            (
                1401,
                ProcInfo {
                    comm: "firefox-bin".into(),
                    ppid: Some(1400),
                    has_tty: false,
                    exe: None,
                    unit: Some(firefox.into()),
                },
            ),
            // GUI app directly forking another GUI app inside its own unit.
            (
                1500,
                ProcInfo {
                    comm: "nautilus".into(),
                    ppid: Some(10),
                    has_tty: false,
                    exe: None,
                    unit: Some(nautilus.into()),
                },
            ),
            (
                1501,
                ProcInfo {
                    comm: "evince".into(),
                    ppid: Some(1500),
                    has_tty: false,
                    exe: None,
                    unit: Some(nautilus.into()),
                },
            ),
        ]
        .into();
        let lookup = |pid| procs.get(&pid).cloned();

        assert!(started_for(music, 1200, &lookup));
        assert!(started_for(alacritty, 900, &lookup));
        assert!(!started_for(alacritty, 902, &lookup));
        assert!(!started_for(alacritty, 903, &lookup));
        assert!(started_for(firefox, 1401, &lookup));
        assert!(started_for(nautilus, 1500, &lookup));
        assert!(!started_for(nautilus, 1501, &lookup));
        // A parent gone or unreadable leaves a non-tty process the unit's.
        assert!(started_for(firefox, 9999, &lookup));
    }

    #[test]
    fn wrappers_are_flatpak_or_matched_by_their_exe() {
        let unit = "app-mechanix-org.example.App@a1b2.service";
        let procs: HashMap<u32, ProcInfo> = [
            (
                10,
                ProcInfo {
                    comm: "systemd".into(),
                    exe: None,
                    ppid: Some(1),
                    has_tty: false,
                    unit: Some("init.scope".into()),
                },
            ),
            // Flatpak's launcher, then the app it starts without exec.
            (
                20,
                ProcInfo {
                    comm: "flatpak".into(),
                    exe: None,
                    ppid: Some(10),
                    has_tty: false,
                    unit: Some(unit.into()),
                },
            ),
            (
                21,
                ProcInfo {
                    comm: "app".into(),
                    exe: None,
                    ppid: Some(20),
                    has_tty: false,
                    unit: Some(unit.into()),
                },
            ),
            // A binfmt_script entry: comm is the script, exe the shell.
            (
                30,
                ProcInfo {
                    comm: "app-launcher".into(),
                    exe: Some("bash".into()),
                    ppid: Some(10),
                    has_tty: false,
                    unit: Some(unit.into()),
                },
            ),
            (
                31,
                ProcInfo {
                    comm: "app".into(),
                    exe: None,
                    ppid: Some(30),
                    has_tty: false,
                    unit: Some(unit.into()),
                },
            ),
        ]
        .into();
        let lookup = |pid| procs.get(&pid).cloned();

        assert!(started_for(unit, 21, &lookup));
        assert!(started_for(unit, 31, &lookup));
    }

    #[test]
    fn escaping_comes_back_undone() {
        for s in ["org.gnome.Nautilus", "foot-server", "a b/c", "Ärger"] {
            assert_eq!(unescape_unit(&escape_unit(s)).as_deref(), Some(s), "{s}");
        }
        assert_eq!(escape_unit("foot-server"), "foot\\x2dserver");
    }
}
