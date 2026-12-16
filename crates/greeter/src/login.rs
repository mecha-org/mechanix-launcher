//! Who can log in, and into what: the system's login accounts, and its
//! `wayland-sessions` entries. greetd lists neither.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use lockscreen::Session;

/// The default session's entry id: offered first.
const DEFAULT_SESSION: &str = "mechanix";

/// The first and last uid of a login account, when `login.defs` doesn't
/// say.
const UID_RANGE: (u32, u32) = (1000, 60000);

/// The login accounts, lowest uid first. An error says what is missing.
pub(crate) fn accounts() -> Result<Vec<String>, String> {
    let defs = std::fs::read_to_string("/etc/login.defs").unwrap_or_default();
    let passwd =
        std::fs::read_to_string("/etc/passwd").map_err(|e| format!("reading /etc/passwd: {e}"))?;
    let accounts = login_accounts(&passwd, uid_range(&defs));
    if accounts.is_empty() {
        return Err("no login account".into());
    }
    Ok(accounts)
}

/// The sessions installed, the Mechanix one first, the rest by name. An
/// error if there are none.
pub(crate) fn sessions() -> Result<Vec<Session>, String> {
    // An entry's id is its file name; the first data dir with it wins.
    let mut found: BTreeMap<String, Option<Session>> = BTreeMap::new();
    for dir in data_dirs() {
        let Ok(entries) = std::fs::read_dir(dir.join("wayland-sessions")) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(id) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".desktop"))
            else {
                continue;
            };
            if found.contains_key(id) {
                continue;
            }
            let session = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| parse(id, &text, &installed));
            // Kept even when unusable: it hides the same id further on.
            found.insert(id.to_string(), session);
        }
    }
    let mut sessions: Vec<Session> = found.into_values().flatten().collect();
    sessions.sort_by_key(|s| (s.id != DEFAULT_SESSION, s.name.to_lowercase()));
    if sessions.is_empty() {
        return Err("no wayland-sessions entry".into());
    }
    Ok(sessions)
}

/// Where the greeter remembers the last login: under
/// `$XDG_STATE_HOME`, else `~/.local/state` (greetd's home for its
/// user).
pub(crate) fn state_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|h| h.join(".local/state"))
        })?;
    Some(base.join("mechanix-greeter/last-login"))
}

fn data_dirs() -> Vec<PathBuf> {
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&dirs)
        .filter(|d| d.is_absolute())
        .collect();
    if dirs.is_empty() {
        vec!["/usr/local/share".into(), "/usr/share".into()]
    } else {
        dirs
    }
}

/// `UID_MIN` and `UID_MAX` from `login.defs`, each defaulting.
fn uid_range(defs: &str) -> (u32, u32) {
    let value = |key: &str| {
        defs.lines()
            .map(str::trim)
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_once(char::is_whitespace))
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| v.trim().parse().ok())
    };
    (
        value("UID_MIN").unwrap_or(UID_RANGE.0),
        value("UID_MAX").unwrap_or(UID_RANGE.1),
    )
}

/// The login accounts in `passwd`: a uid in `range` and a shell that logs
/// in, lowest uid first.
fn login_accounts(passwd: &str, (min, max): (u32, u32)) -> Vec<String> {
    let mut accounts: Vec<(u32, String)> = passwd
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(':').collect();
            let [name, _, uid, _, _, _, shell] = fields[..] else {
                return None;
            };
            let uid: u32 = uid.parse().ok()?;
            // Per POSIX/getpwnam, an empty shell field defaults to `/bin/sh`.
            let logs_in = if shell.is_empty() {
                true
            } else {
                let shell = Path::new(shell).file_name()?.to_str()?;
                !matches!(shell, "nologin" | "false")
            };
            ((min..=max).contains(&uid) && logs_in && !name.is_empty())
                .then(|| (uid, name.to_string()))
        })
        .collect();
    accounts.sort();
    accounts.into_iter().map(|(_, name)| name).collect()
}

/// Whether `path` is a regular file with any execute bit set (`TryExec`).
fn is_executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Whether a `TryExec` program is installed: an absolute executable path,
/// or an executable name on `$PATH`.
fn installed(program: &str) -> bool {
    let path = Path::new(program);
    if path.is_absolute() {
        return is_executable(path);
    }
    let paths = std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into());
    std::env::split_paths(&paths).any(|dir| is_executable(&dir.join(program)))
}

/// The session in an entry's `[Desktop Entry]` group: its `Name`, `Exec`
/// and `DesktopNames`. `None` for one that is `Hidden` or `NoDisplay`, has
/// no `Exec`, or whose `TryExec` isn't `installed`. A session entry's `Exec`
/// has no field codes: it is the command line as is.
fn parse(id: &str, entry: &str, installed: &dyn Fn(&str) -> bool) -> Option<Session> {
    let mut in_entry = false;
    let mut keys: BTreeMap<&str, &str> = BTreeMap::new();
    for line in entry.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if let Some((key, value)) = line.split_once('=').filter(|_| in_entry) {
            keys.entry(key.trim()).or_insert(value.trim());
        }
    }
    if keys.get("Hidden") == Some(&"true") || keys.get("NoDisplay") == Some(&"true") {
        return None;
    }
    if let Some(program) = keys.get("TryExec")
        && !installed(program)
    {
        return None;
    }
    let exec = keys.get("Exec").filter(|e| !e.is_empty())?;
    let names = keys
        .get("DesktopNames")
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
        .unwrap_or(id);
    let desktops: Vec<&str> = names.split(';').filter(|n| !n.is_empty()).collect();
    // A `DesktopNames=` with nothing in it falls back to the entry id.
    let desktops = if desktops.is_empty() {
        vec![id]
    } else {
        desktops
    };
    // Set before PAM opens the session, so logind registers it as a
    // Wayland session of this desktop.
    let env = vec![
        "XDG_SESSION_TYPE=wayland".to_string(),
        format!("XDG_CURRENT_DESKTOP={}", desktops.join(":")),
        format!(
            "XDG_SESSION_DESKTOP={}",
            desktops.first().copied().unwrap_or(id)
        ),
    ];
    Some(Session {
        id: id.to_string(),
        name: keys.get("Name").copied().unwrap_or(id).to_string(),
        command: exec.to_string(),
        env,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "\
root:x:0:0:root:/root:/bin/bash
greetd:x:984:984:greetd daemon:/var/lib/greetd:/usr/sbin/nologin
guest:x:1001:1001::/home/guest:/bin/bash
mecha:x:1000:1000::/home/mecha:/bin/bash
locked:x:999:999::/home/locked:/bin/bash
svc:x:1002:1002::/:/sbin/nologin
nobody:x:65534:65534:Kernel Overflow User:/:/sbin/nologin
";

    #[test]
    fn login_accounts_come_lowest_uid_first() {
        assert_eq!(login_accounts(PASSWD, UID_RANGE), vec!["mecha", "guest"]);
    }

    #[test]
    fn system_and_shell_less_accounts_do_not_log_in() {
        let passwd = "root:x:0:0::/root:/bin/bash\nsvc:x:1002:1002::/:/usr/bin/false\n";
        assert!(login_accounts(passwd, UID_RANGE).is_empty());
        assert!(login_accounts("broken:line\n", UID_RANGE).is_empty());
        // Empty shell field defaults to `/bin/sh`.
        let empty_shell = "defaultsh:x:1003:1003::/home/defaultsh:\n";
        assert_eq!(login_accounts(empty_shell, UID_RANGE), vec!["defaultsh"]);
    }

    #[test]
    fn login_defs_sets_the_range() {
        let defs = "# comment\nUID_MIN\t\t 1001\nUID_MAX 2000\n";
        assert_eq!(uid_range(defs), (1001, 2000));
        assert_eq!(login_accounts(PASSWD, uid_range(defs)), vec!["guest"]);
        assert_eq!(uid_range(""), UID_RANGE);
    }

    const MECHANIX: &str = "\
[Desktop Entry]
Name=Mechanix
Exec=/usr/bin/mechanix-session
TryExec=/usr/bin/mechanix-session
Type=Application
DesktopNames=mechanix;
[Desktop Action other]
Exec=/bin/false
";

    #[test]
    fn an_entry_gives_the_command_and_its_desktop() {
        assert_eq!(
            parse("mechanix", MECHANIX, &|_| true),
            Some(Session {
                id: "mechanix".into(),
                name: "Mechanix".into(),
                command: "/usr/bin/mechanix-session".into(),
                env: vec![
                    "XDG_SESSION_TYPE=wayland".into(),
                    "XDG_CURRENT_DESKTOP=mechanix".into(),
                    "XDG_SESSION_DESKTOP=mechanix".into(),
                ],
            })
        );
    }

    #[test]
    fn several_desktop_names_join_for_the_current_desktop() {
        let entry =
            "[Desktop Entry]\nName=Other\nExec=other-session --wayland\nDesktopNames=One;Two\n";
        let s = parse("other", entry, &|_| true).unwrap();
        assert_eq!(s.command, "other-session --wayland");
        assert_eq!(s.env[1], "XDG_CURRENT_DESKTOP=One:Two");
        assert_eq!(s.env[2], "XDG_SESSION_DESKTOP=One");
    }

    #[test]
    fn an_empty_desktop_names_falls_back_to_the_entry_id() {
        for names in ["", ";"] {
            let entry = format!("[Desktop Entry]\nName=Other\nExec=other\nDesktopNames={names}\n");
            let s = parse("other", &entry, &|_| true).unwrap();
            assert_eq!(s.env[1], "XDG_CURRENT_DESKTOP=other");
            assert_eq!(s.env[2], "XDG_SESSION_DESKTOP=other");
        }
    }

    #[test]
    fn unusable_entries_are_left_out() {
        assert_eq!(parse("mechanix", MECHANIX, &|_| false), None);
        assert_eq!(parse("x", "[Desktop Entry]\nName=x\n", &|_| true), None);
        let hidden = "[Desktop Entry]\nName=x\nExec=x\nHidden=true\n";
        assert_eq!(parse("x", hidden, &|_| true), None);
        let no_display = "[Desktop Entry]\nName=x\nExec=x\nNoDisplay=true\n";
        assert_eq!(parse("x", no_display, &|_| true), None);
    }

    #[test]
    fn installed_finds_executable_paths_and_path_names() {
        assert!(installed("/bin/sh"));
        assert!(installed("sh"));
        assert!(!installed("/nonexistent/program"));
        assert!(!installed("/etc/passwd"));
    }
}
