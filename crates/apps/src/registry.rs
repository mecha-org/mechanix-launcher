//! Groups the compositor's open windows into running apps.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use mecha_wayland::prelude::*;

use crate::entries::scan_dirs;
use crate::units::scope_app_id;
use crate::watch::Watch;
use crate::{DesktopApp, EntryEnv};

/// What identifies a running app.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AppKey {
    /// An installed app: its desktop entry's id.
    Entry(String),
    /// A process whose windows match no entry: its windows go together.
    Process(u32),
    /// A window with nothing else to go by: an app of its own.
    Window(ToplevelId),
}

/// One running app: its windows, and the dialogs over them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningApp {
    pub key: AppKey,
    /// Index into the entries slice given to [`group`], when one matches.
    pub entry: Option<usize>,
    pub windows: Vec<ToplevelId>,
    /// The dialogs open over its windows, a dialog's own dialogs included.
    pub dialogs: Vec<ToplevelId>,
    /// Whether one of its dialogs is modal.
    pub modal: bool,
    /// The processes its windows and dialogs belong to, where known.
    pub pids: Vec<u32>,
    /// The window to activate: the most recently activated one.
    pub front: ToplevelId,
    /// The highest `last_activated` of the windows.
    pub last_used: u64,
    /// For an app without an entry, what there is to name it by: its first
    /// window's app id, or else its title. Empty for an entry, so a title
    /// change is not a change to the running apps.
    pub title: String,
}

/// Running apps from the open windows, most recently used first. A window
/// belongs to, in order:
///
/// 1. its parent's app, if it has a parent: it is one of its dialogs;
/// 2. the entry its app id matches ([`match_entry`]);
/// 3. the entry the app id of the systemd unit it runs in matches, when its
///    process is what the unit was started for, not something started from
///    within it (`scope_app`, from its pid; see
///    [`unit_app_id`](crate::unit_app_id));
/// 4. the app of another window of its process;
/// 5. its process, or itself when its pid is unknown.
///
/// An app id that matches no entry groups nothing: unrelated apps often
/// share one (`python3`, `electron`).
pub fn group(
    toplevels: &[ToplevelInfo],
    entries: &[DesktopApp],
    scope_app: impl Fn(u32) -> Option<String>,
) -> Vec<RunningApp> {
    // Each window without a parent, with the entry it matches itself.
    let tops: Vec<(&ToplevelInfo, Option<usize>)> = toplevels
        .iter()
        .filter(|t| t.parent.is_none())
        .map(|t| {
            let entry = Some(t.app_id.as_str())
                .filter(|id| !id.is_empty())
                .and_then(|id| match_entry(id, entries))
                .or_else(|| match_entry(&scope_app(t.pid?)?, entries));
            (t, entry)
        })
        .collect();
    let by_pid: HashMap<u32, usize> = tops
        .iter()
        .filter_map(|&(t, entry)| Some((t.pid?, entry?)))
        .collect();
    let mut apps: Vec<RunningApp> = Vec::new();
    let mut index: HashMap<AppKey, usize> = HashMap::new();
    for (t, entry) in tops {
        let entry = entry.or_else(|| by_pid.get(&t.pid?).copied());
        let key = match (entry, t.pid) {
            (Some(i), _) => AppKey::Entry(entries[i].id.clone()),
            (None, Some(pid)) => AppKey::Process(pid),
            (None, None) => AppKey::Window(t.id),
        };
        match index.get(&key) {
            Some(&i) => {
                let app = &mut apps[i];
                app.windows.push(t.id);
                app.pids.extend(t.pid.filter(|p| !app.pids.contains(p)));
                if t.last_activated > app.last_used {
                    app.last_used = t.last_activated;
                    app.front = t.id;
                }
            }
            None => {
                let title = match (entry, t.app_id.is_empty()) {
                    (Some(_), _) => String::new(),
                    (None, false) => t.app_id.clone(),
                    (None, true) => t.title.clone(),
                };
                index.insert(key.clone(), apps.len());
                apps.push(RunningApp {
                    key,
                    entry,
                    windows: vec![t.id],
                    dialogs: Vec::new(),
                    modal: false,
                    pids: t.pid.into_iter().collect(),
                    front: t.id,
                    last_used: t.last_activated,
                    title,
                });
            }
        }
    }
    let parent_of: HashMap<ToplevelId, ToplevelId> = toplevels
        .iter()
        .filter_map(|t| Some((t.id, t.parent?)))
        .collect();
    for t in toplevels.iter().filter(|t| t.parent.is_some()) {
        // Up to the window without a parent; bounded, in case of a cycle.
        let mut top = t.id;
        for _ in 0..toplevels.len() {
            match parent_of.get(&top) {
                Some(&p) => top = p,
                None => break,
            }
        }
        if let Some(app) = apps.iter_mut().find(|a| a.windows.contains(&top)) {
            app.dialogs.push(t.id);
            app.modal |= t.modal;
            app.pids.extend(t.pid.filter(|p| !app.pids.contains(p)));
        }
    }
    // Stable, so equally recent apps keep the order they were first seen in.
    apps.sort_by_key(|a| Reverse(a.last_used));
    apps
}

/// The entry an app id belongs to: by desktop id, then `StartupWMClass`,
/// then the basename of the command, then (for a reverse-DNS id) by its
/// last part as the desktop id, all case-insensitively. Entries the lists
/// leave out (`no_display`) match too; where a rule matches several
/// entries, a listed one wins.
pub fn match_entry(app_id: &str, entries: &[DesktopApp]) -> Option<usize> {
    let want = app_id.to_lowercase();
    let by_id = |e: &DesktopApp| {
        let id = e.id.to_lowercase();
        id.strip_suffix(".desktop").unwrap_or(&id) == want
    };
    let by_class = |e: &DesktopApp| {
        e.startup_wm_class
            .as_deref()
            .is_some_and(|c| c.to_lowercase() == want)
    };
    let by_exec = |e: &DesktopApp| {
        e.exec
            .first()
            .and_then(|c| Path::new(c).file_name())
            .is_some_and(|n| n.to_string_lossy().to_lowercase() == want)
    };
    let last = want.rsplit_once('.').map(|(_, last)| last);
    let by_last = |e: &DesktopApp| {
        let id = e.id.to_lowercase();
        last.is_some_and(|last| id.strip_suffix(".desktop").unwrap_or(&id) == last)
    };
    let rules: [&dyn Fn(&DesktopApp) -> bool; 4] = [&by_id, &by_class, &by_exec, &by_last];
    rules.iter().find_map(|rule| {
        let listed = entries.iter().position(|e| !e.no_display && rule(e));
        listed.or_else(|| entries.iter().position(rule))
    })
}

/// The installed apps and the running ones. Rebuilt by [`RegistryModule`].
pub struct Registry {
    data_dirs: Vec<PathBuf>,
    env: EntryEnv,
    entries: Vec<DesktopApp>,
    apps: Vec<RunningApp>,
    watch: Option<Watch>,
}

impl Resource for Registry {}

impl Registry {
    /// Running apps, most recently used first.
    pub fn apps(&self) -> &[RunningApp] {
        &self.apps
    }

    /// Installed apps, A-Z, the ones the lists leave out (`no_display`)
    /// included; [`RunningApp::entry`] indexes this.
    pub fn entries(&self) -> &[DesktopApp] {
        &self.entries
    }

    /// The installed apps the lists show, A-Z.
    pub fn listed(&self) -> impl Iterator<Item = &DesktopApp> {
        self.entries.iter().filter(|e| !e.no_display)
    }

    /// The running app of `entries()[entry]`, if it is running.
    pub fn running_entry(&self, entry: usize) -> Option<&RunningApp> {
        self.apps.iter().find(|a| a.entry == Some(entry))
    }

    /// The running app of the entry with desktop id `id`, if it runs.
    pub fn running_id(&self, id: &str) -> Option<&RunningApp> {
        let entry = self.entries.iter().position(|e| e.id == id)?;
        self.running_entry(entry)
    }

    /// A registry holding exactly `entries` and `apps`, for tests of
    /// consumers that need no compositor or scan.
    #[doc(hidden)]
    pub fn fixture(entries: Vec<DesktopApp>, apps: Vec<RunningApp>) -> Registry {
        Registry {
            data_dirs: Vec::new(),
            env: EntryEnv::from_env(),
            entries,
            apps,
            watch: None,
        }
    }

    /// Rescans the entries, and watches directories that appeared; whether
    /// the entries changed.
    fn rescan(&mut self) -> bool {
        let (entries, entry_dirs) = scan_dirs(&self.data_dirs, &self.env);
        if let Some(watch) = &mut self.watch {
            watch.add(&self.data_dirs, &entry_dirs);
        }
        let changed = entries != self.entries;
        self.entries = entries;
        changed
    }

    fn regroup(&mut self, toplevels: &Toplevels) {
        let infos: Vec<ToplevelInfo> = toplevels.iter().cloned().collect();
        self.apps = group(&infos, &self.entries, scope_app_id);
    }
}

/// Signalled when [`Registry`] changed: the running apps differ (a window
/// came, went or was activated, or a window with no app id was renamed;
/// other title changes do not count), or a rescan found different
/// installed apps.
pub struct RegistryChanged;
impl Signal for RegistryChanged {}

/// Signalled, with [`RegistryChanged`], when a rescan found different
/// installed apps.
pub struct InstalledChanged;
impl Signal for InstalledChanged {}

/// Keeps a [`Registry`] current. Install after `ToplevelsModule`, and after
/// `RingModule` for installs and removals to show while running.
///
/// Entries are rescanned a second after their directories change (an
/// inotify watch on every directory holding entries, and on each data dir
/// for an `applications` appearing).
pub struct RegistryModule {
    pub data_dirs: Vec<PathBuf>,
}

impl Module for RegistryModule {
    fn install(self, app: &mut App) {
        let env = EntryEnv::from_env();
        let (entries, entry_dirs) = scan_dirs(&self.data_dirs, &env);
        let ring = app.has_resource::<Ring>();
        let watch = ring.then(|| Watch::new(&self.data_dirs, &entry_dirs));
        let mut registry = Registry {
            entries,
            data_dirs: self.data_dirs,
            env,
            apps: Vec::new(),
            watch,
        };
        if app.has_resource::<Toplevels>() {
            registry.regroup(app.resource::<Toplevels>());
        }
        app.insert_resource(registry);
        app.system(on_toplevels_changed);
        if ring {
            app.system(on_before_wait).system(on_io);
        }
    }
}

fn on_toplevels_changed(app: &mut App, _: &ToplevelsChanged) {
    if !app.has_resource::<Toplevels>() {
        return;
    }
    let changed = {
        let (toplevels, mut registry) = app.query::<(Res<Toplevels>, ResMut<Registry>)>();
        let before = std::mem::take(&mut registry.apps);
        registry.regroup(&toplevels);
        registry.apps != before
    };
    if changed {
        app.signal(RegistryChanged);
    }
}

// Installed with a `Ring` only.
fn on_before_wait(app: &mut App, _: &BeforeWait) {
    let (mut registry, mut ring) = app.query::<(ResMut<Registry>, ResMut<Ring>)>();
    if let Some(watch) = &mut registry.watch {
        watch.arm(&mut ring);
    }
}

fn on_io(app: &mut App, e: &IoEvent) {
    let settled = {
        let (mut registry, mut ring) = app.query::<(ResMut<Registry>, ResMut<Ring>)>();
        registry
            .watch
            .as_mut()
            .is_some_and(|watch| watch.complete(&mut ring, e))
    };
    if settled {
        rescan(app);
    }
}

/// Rescan the entries, and regroup the running apps if they changed.
fn rescan(app: &mut App) {
    let changed = if app.has_resource::<Toplevels>() {
        let (toplevels, mut registry) = app.query::<(Res<Toplevels>, ResMut<Registry>)>();
        let changed = registry.rescan();
        if changed {
            registry.regroup(toplevels);
        }
        changed
    } else {
        app.resource_mut::<Registry>().rescan()
    };
    if changed {
        app.signal(InstalledChanged);
        app.signal(RegistryChanged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u32) -> ToplevelId {
        ToplevelId::from_raw(n)
    }

    fn win(n: u32, app_id: &str, last_activated: u64) -> ToplevelInfo {
        ToplevelInfo {
            id: id(n),
            title: String::new(),
            app_id: app_id.into(),
            activated: false,
            fullscreen: false,
            parent: None,
            pid: None,
            modal: false,
            activation_token: None,
            last_activated,
        }
    }

    fn in_process(mut w: ToplevelInfo, pid: u32) -> ToplevelInfo {
        w.pid = Some(pid);
        w
    }

    fn entry(id: &str, exec: &str, wm_class: Option<&str>) -> DesktopApp {
        DesktopApp {
            id: id.into(),
            name: id.into(),
            exec: exec.split(' ').map(String::from).collect(),
            startup_wm_class: wm_class.map(String::from),
            path: PathBuf::from(format!("/usr/share/applications/{id}")),
            ..Default::default()
        }
    }

    /// Entries for the app ids the tests use.
    fn installed() -> Vec<DesktopApp> {
        ["a", "b", "c", "notes", "clock", "org.mecha.notes"]
            .into_iter()
            .map(|id| entry(&format!("{id}.desktop"), id, None))
            .collect()
    }

    fn key(id: &str) -> AppKey {
        AppKey::Entry(format!("{id}.desktop"))
    }

    /// Group with no unit to look up.
    fn group_plain(toplevels: &[ToplevelInfo], entries: &[DesktopApp]) -> Vec<RunningApp> {
        group(toplevels, entries, |_| None)
    }

    #[test]
    fn windows_of_one_entry_group_whatever_the_case() {
        let apps = group_plain(
            &[win(1, "Org.Mecha.Notes", 1), win(2, "org.mecha.notes", 2)],
            &installed(),
        );
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].key, key("org.mecha.notes"));
        assert_eq!(apps[0].windows, [id(1), id(2)]);
    }

    #[test]
    fn an_app_id_without_an_entry_groups_nothing() {
        // Two unrelated apps both calling themselves `python3`.
        let apps = group_plain(
            &[
                in_process(win(1, "python3", 1), 10),
                in_process(win(2, "python3", 2), 20),
                win(3, "python3", 3),
            ],
            &installed(),
        );
        let keys: Vec<_> = apps.iter().map(|a| a.key.clone()).collect();
        assert_eq!(
            keys,
            [
                AppKey::Window(id(3)),
                AppKey::Process(20),
                AppKey::Process(10)
            ]
        );
        assert!(apps.iter().all(|a| a.title == "python3"));
    }

    #[test]
    fn one_process_without_an_entry_is_one_app() {
        let apps = group_plain(
            &[
                in_process(win(1, "tool", 1), 10),
                in_process(win(2, "", 2), 10),
            ],
            &installed(),
        );
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].key, AppKey::Process(10));
        assert_eq!(apps[0].title, "tool", "named by its first window");
    }

    #[test]
    fn the_unit_names_the_app_when_the_app_id_does_not() {
        let scope = |pid| (pid == 10).then(|| "notes".to_string());
        let apps = group(
            &[
                in_process(win(1, "python3", 1), 10),
                in_process(win(2, "python3", 2), 20),
            ],
            &installed(),
            scope,
        );
        let notes = apps.iter().find(|a| a.key == key("notes")).unwrap();
        assert_eq!(notes.windows, [id(1)]);
        assert!(apps.iter().any(|a| a.key == AppKey::Process(20)));
    }

    #[test]
    fn the_app_id_outranks_the_unit() {
        // An app started from a terminal runs in the terminal's unit.
        let terminal = |_| Some("a".to_string());
        let apps = group(
            &[in_process(win(1, "clock", 1), 10)],
            &installed(),
            terminal,
        );
        assert_eq!(apps[0].key, key("clock"));
    }

    #[test]
    fn a_process_goes_with_its_known_window() {
        let apps = group_plain(
            &[
                in_process(win(1, "notes", 1), 10),
                in_process(win(2, "helper", 2), 10),
            ],
            &installed(),
        );
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].key, key("notes"));
        assert_eq!(apps[0].windows, [id(1), id(2)]);
    }

    #[test]
    fn child_windows_never_make_cards() {
        let mut dialog = win(2, "notes", 5);
        dialog.parent = Some(id(1));
        assert!(group_plain(&[dialog.clone()], &installed()).is_empty());
        let apps = group_plain(&[win(1, "notes", 1), dialog], &installed());
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].windows, [id(1)]);
    }

    #[test]
    fn dialogs_go_with_their_windows_app_however_deep() {
        let mut dialog = win(2, "", 5);
        dialog.parent = Some(id(1));
        let mut inner = win(3, "other", 6);
        inner.parent = Some(id(2));
        inner.modal = true;
        let apps = group_plain(
            &[win(1, "notes", 1), dialog, inner, win(4, "clock", 2)],
            &installed(),
        );
        assert_eq!(apps.len(), 2);
        let notes = apps.iter().find(|a| a.windows == [id(1)]).unwrap();
        assert_eq!(notes.dialogs, [id(2), id(3)]);
        assert!(notes.modal);
        let clock = apps.iter().find(|a| a.windows == [id(4)]).unwrap();
        assert!(clock.dialogs.is_empty());
        assert!(!clock.modal);
    }

    #[test]
    fn empty_app_id_is_its_own_app() {
        let apps = group_plain(&[win(1, "", 1), win(2, "", 2)], &installed());
        assert_eq!(apps.len(), 2);
        assert!(apps.iter().any(|a| a.key == AppKey::Window(id(1))));
        assert!(apps.iter().any(|a| a.key == AppKey::Window(id(2))));
        assert!(apps.iter().all(|a| a.entry.is_none()));
    }

    #[test]
    fn window_keyed_app_carries_its_title_and_a_rename_is_a_change() {
        let mut lone = win(1, "", 1);
        lone.title = "Scratch".into();
        let mut notes = win(2, "notes", 2);
        notes.title = "Shopping list".into();
        let apps = group_plain(&[lone.clone(), notes.clone()], &installed());
        let by_window = apps
            .iter()
            .find(|a| a.key == AppKey::Window(id(1)))
            .unwrap();
        assert_eq!(by_window.title, "Scratch");
        let by_entry = apps.iter().find(|a| a.key == key("notes")).unwrap();
        assert_eq!(by_entry.title, "", "an entry names its own card");

        // Renaming the window-keyed app's window changes the running apps;
        // renaming an entry's window does not.
        let mut renamed = lone.clone();
        renamed.title = "Renamed".into();
        assert_ne!(group_plain(&[renamed, notes.clone()], &installed()), apps);
        let mut retitled = notes;
        retitled.title = "Todo".into();
        assert_eq!(group_plain(&[lone, retitled], &installed()), apps);
    }

    #[test]
    fn front_is_most_recently_activated() {
        let apps = group_plain(
            &[win(1, "a", 3), win(2, "a", 7), win(3, "a", 7)],
            &installed(),
        );
        assert_eq!(apps[0].front, id(2));
        assert_eq!(apps[0].last_used, 7);
    }

    #[test]
    fn apps_order_most_recent_first() {
        let apps = group_plain(
            &[
                win(1, "a", 1),
                win(2, "b", 9),
                win(3, "c", 1),
                win(4, "a", 4),
            ],
            &installed(),
        );
        let keys: Vec<_> = apps.iter().map(|a| a.key.clone()).collect();
        assert_eq!(keys, [key("b"), key("a"), key("c")]);
    }

    #[test]
    fn grouped_app_carries_its_entry() {
        let entries = [entry("foot.desktop", "foot", None)];
        assert_eq!(
            group_plain(&[win(1, "foot", 1)], &entries)[0].entry,
            Some(0)
        );
    }

    #[test]
    fn a_reverse_dns_id_matches_by_its_last_part() {
        let entries = [entry("calculator.desktop", "calc", None)];
        assert_eq!(match_entry("org.example.Calculator", &entries), Some(0));
    }

    #[test]
    fn match_entry_rules_in_order() {
        let entries = [
            entry("org.gnome.Nautilus.desktop", "nautilus", None),
            entry("org.mozilla.firefox.desktop", "sh -c x", Some("firefox")),
            entry("foot-server.desktop", "/usr/bin/foot --server", None),
        ];
        assert_eq!(match_entry("org.gnome.nautilus", &entries), Some(0));
        assert_eq!(match_entry("firefox", &entries), Some(1));
        assert_eq!(match_entry("foot", &entries), Some(2));
        assert_eq!(match_entry("nothing", &entries), None);
        // The desktop id outranks a command basename that also matches.
        let clash = [
            entry("a.desktop", "/bin/b", None),
            entry("b.desktop", "other", None),
        ];
        assert_eq!(match_entry("b", &clash), Some(1));
    }

    #[test]
    fn rescan_reports_only_real_changes() {
        let root = std::env::temp_dir().join(format!("apps-rescan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let apps = root.join("applications");
        std::fs::create_dir_all(&apps).unwrap();
        let mut registry = Registry {
            data_dirs: vec![root.clone()],
            env: EntryEnv::from_env(),
            entries: Vec::new(),
            apps: Vec::new(),
            watch: None,
        };
        assert!(!registry.rescan());
        std::fs::write(
            apps.join("a.desktop"),
            "[Desktop Entry]\nType=Application\nName=A\nExec=a\n",
        )
        .unwrap();
        assert!(registry.rescan());
        assert!(!registry.rescan());
        assert_eq!(registry.entries().len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
