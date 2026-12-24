//! Installed applications, read from freedesktop `.desktop` entries
//! (Desktop Entry Specification 1.5).

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// An installed application.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopApp {
    /// Desktop file ID: its path under `applications/`, `/` as `-`.
    pub id: String,
    /// `Name`, in the user's language.
    pub name: String,
    /// `GenericName`, in the user's language ("Web Browser").
    pub generic_name: Option<String>,
    /// `Keywords`, in the user's language: more words search matches.
    pub keywords: Vec<String>,
    /// `Categories` has `TerminalEmulator`: a terminal, for apps with
    /// `Terminal` to run in.
    pub terminal_emulator: bool,
    /// The command, field codes expanded or dropped. Empty for a D-Bus
    /// activatable entry without `Exec`.
    pub exec: Vec<String>,
    pub icon: Option<String>,
    /// `StartupWMClass`: the app id its windows are expected to carry.
    pub startup_wm_class: Option<String>,
    /// The `.desktop` file it was read from.
    pub path: PathBuf,
    /// `DBusActivatable`: started through D-Bus activation, its `Exec` the
    /// fallback.
    pub dbus_activatable: bool,
    /// `Terminal`: runs in a terminal.
    pub terminal: bool,
    /// Left out of the app lists, yet still installed: windows match it and
    /// it can open files. `NoDisplay`, or `OnlyShowIn`/`NotShowIn` leaving
    /// out this desktop.
    pub no_display: bool,
    /// `X-TerminalArgExec`: for a terminal emulator, the option before a
    /// command to run (xdg-terminal-exec's key).
    pub terminal_arg_exec: Option<String>,
}

/// What reading an entry depends on besides its text.
#[derive(Debug, Clone)]
pub struct EntryEnv {
    /// The `Key[locale]` suffixes to use, best first.
    pub locales: Vec<String>,
    /// `XDG_CURRENT_DESKTOP`, in order.
    pub desktops: Vec<String>,
    /// Whether a `TryExec` program is installed.
    pub installed: fn(&str) -> bool,
}

impl EntryEnv {
    /// From the process environment: the locale from `LC_ALL`,
    /// `LC_MESSAGES` or `LANG`, and `XDG_CURRENT_DESKTOP`.
    pub fn from_env() -> EntryEnv {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let locale = var("LC_ALL")
            .or_else(|| var("LC_MESSAGES"))
            .or_else(|| var("LANG"));
        EntryEnv {
            locales: locale.as_deref().map(locale_keys).unwrap_or_default(),
            desktops: var("XDG_CURRENT_DESKTOP")
                .map(|d| {
                    d.split(':')
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default(),
            installed: program_installed,
        }
    }
}

/// The suffixes a `lang_COUNTRY.ENCODING@MODIFIER` locale matches, best
/// first: `lang_COUNTRY@MODIFIER`, `lang_COUNTRY`, `lang@MODIFIER`, `lang`.
/// The encoding takes no part.
fn locale_keys(locale: &str) -> Vec<String> {
    let (rest, modifier) = match locale.split_once('@') {
        Some((rest, modifier)) => (rest, Some(modifier)),
        None => (locale, None),
    };
    let rest = rest.split_once('.').map_or(rest, |(rest, _)| rest);
    if rest.is_empty() || rest == "C" || rest == "POSIX" {
        return Vec::new();
    }
    let (lang, country) = match rest.split_once('_') {
        Some((lang, country)) => (lang, Some(country)),
        None => (rest, None),
    };
    let mut keys = Vec::new();
    if let (Some(country), Some(modifier)) = (country, modifier) {
        keys.push(format!("{lang}_{country}@{modifier}"));
    }
    if let Some(country) = country {
        keys.push(format!("{lang}_{country}"));
    }
    if let Some(modifier) = modifier {
        keys.push(format!("{lang}@{modifier}"));
    }
    keys.push(lang.to_string());
    keys
}

/// Whether `program`, a path or a name on `PATH`, is an executable file.
fn program_installed(program: &str) -> bool {
    find_program(program).is_some()
}

/// The executable file `name` names: itself when it has a `/`, else the
/// first on `PATH`.
pub(crate) fn find_program(name: &str) -> Option<String> {
    let executable = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if name.contains('/') {
        return executable(Path::new(name)).then(|| name.to_owned());
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| executable(candidate))
        .and_then(|found| found.into_os_string().into_string().ok())
}

/// The keys [`parse`] reads, by index into [`Fields`].
#[derive(Clone, Copy)]
enum Key {
    Type,
    Hidden,
    TryExec,
    Name,
    GenericName,
    Keywords,
    Icon,
    Exec,
    DBusActivatable,
    NoDisplay,
    OnlyShowIn,
    NotShowIn,
    Categories,
    StartupWmClass,
    Terminal,
    TerminalArgExec,
}

const KEYS: usize = Key::TerminalArgExec as usize + 1;

impl Key {
    /// The key a line's name is, and whether it takes `[locale]` values.
    fn of(name: &str) -> Option<(Key, bool)> {
        Some(match name {
            "Type" => (Key::Type, false),
            "Hidden" => (Key::Hidden, false),
            "TryExec" => (Key::TryExec, false),
            "Name" => (Key::Name, true),
            "GenericName" => (Key::GenericName, true),
            "Keywords" => (Key::Keywords, true),
            "Icon" => (Key::Icon, true),
            "Exec" => (Key::Exec, false),
            "DBusActivatable" => (Key::DBusActivatable, false),
            "NoDisplay" => (Key::NoDisplay, false),
            "OnlyShowIn" => (Key::OnlyShowIn, false),
            "NotShowIn" => (Key::NotShowIn, false),
            "Categories" => (Key::Categories, false),
            "StartupWMClass" => (Key::StartupWmClass, false),
            "Terminal" => (Key::Terminal, false),
            "X-TerminalArgExec" => (Key::TerminalArgExec, false),
            _ => return None,
        })
    }
}

/// The values [`parse`] reads from the `[Desktop Entry]` group, in one pass
/// that keeps nothing else: for a localized key, the value for the best of
/// the locales, else the plain one. Of repeats, the last.
struct Fields<'a>([Option<&'a str>; KEYS]);

impl<'a> Fields<'a> {
    fn read(contents: &'a str, locales: &[String]) -> Fields<'a> {
        // How good each kept value's locale is: its index in `locales`, or
        // `locales.len()` for the plain value.
        let mut best: [Option<(usize, &str)>; KEYS] = [None; KEYS];
        let mut in_entry = false;
        for line in contents.lines() {
            let line = line.trim_start();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') {
                // The first group is `[Desktop Entry]`; the groups after it
                // (actions, extensions) aren't read.
                if in_entry {
                    break;
                }
                in_entry = line.trim_end() == "[Desktop Entry]";
                continue;
            }
            if !in_entry {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim_end();
            let (name, locale) = match key.strip_suffix(']').and_then(|k| k.split_once('[')) {
                Some((name, locale)) => (name, Some(locale)),
                None => (key, None),
            };
            let Some((key, localized)) = Key::of(name) else {
                continue;
            };
            let rank = match locale {
                None => locales.len(),
                Some(locale) if localized => match locales.iter().position(|l| l == locale) {
                    Some(rank) => rank,
                    None => continue,
                },
                Some(_) => continue,
            };
            let slot = &mut best[key as usize];
            if slot.is_none_or(|(kept, _)| rank <= kept) {
                *slot = Some((rank, value.trim()));
            }
        }
        Fields(best.map(|b| b.map(|(_, value)| value)))
    }

    fn get(&self, key: Key) -> Option<&'a str> {
        self.0[key as usize]
    }

    fn boolean(&self, key: Key) -> bool {
        self.get(key) == Some("true")
    }
}

/// A string value with its escapes undone: `\s`, `\n`, `\t`, `\r`, `\\`.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// A list value: split on `;` (`\;` is a literal one), each item unescaped,
/// empty items dropped.
fn list(value: &str) -> Vec<String> {
    let mut items = Vec::new();
    for item in split_list(value) {
        let item = unescape_list_item(item);
        if !item.is_empty() {
            items.push(item);
        }
    }
    items
}

/// `value` split on the `;`s that aren't escaped.
fn split_list(value: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(value);
    std::iter::from_fn(move || {
        let s = rest?;
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b';' => {
                    rest = Some(&s[i + 1..]);
                    return Some(&s[..i]);
                }
                _ => i += 1,
            }
        }
        rest = None;
        Some(s)
    })
}

/// A list item with its escapes undone, `\;` included.
fn unescape_list_item(item: &str) -> String {
    if !item.contains('\\') {
        return item.to_owned();
    }
    unescape(&item.replace("\\;", ";"))
}

/// Whether `OnlyShowIn`/`NotShowIn` let this desktop list the entry: the
/// first of `desktops` either names decides; with none named, it shows
/// unless `OnlyShowIn` is set.
fn shows_in(only: &[String], not: &[String], desktops: &[String]) -> bool {
    for desktop in desktops {
        if only.contains(desktop) {
            return true;
        }
        if not.contains(desktop) {
            return false;
        }
    }
    only.is_empty()
}

/// The application in `contents`, read from `path` as desktop file ID `id`.
/// `None` when it isn't an application, is `Hidden` (deleted), its
/// `TryExec` program isn't installed, or it lacks a `Name` or a command.
pub fn parse(id: &str, path: &Path, contents: &str, env: &EntryEnv) -> Option<DesktopApp> {
    let fields = Fields::read(contents, &env.locales);
    if fields.get(Key::Type) != Some("Application") || fields.boolean(Key::Hidden) {
        return None;
    }
    if let Some(program) = fields.get(Key::TryExec)
        && !(env.installed)(&unescape(program))
    {
        return None;
    }
    let string = |key| {
        let value = unescape(fields.get(key)?);
        (!value.is_empty()).then_some(value)
    };
    let name = string(Key::Name)?;
    let icon = string(Key::Icon);
    let dbus_activatable = fields.boolean(Key::DBusActivatable);
    let codes = Codes {
        icon: icon.as_deref(),
        name: &name,
        file: path,
    };
    let exec = match fields.get(Key::Exec) {
        Some(exec) => exec_argv(exec, &codes)?,
        None if dbus_activatable => Vec::new(),
        None => return None,
    };
    let shown = match (fields.get(Key::OnlyShowIn), fields.get(Key::NotShowIn)) {
        (None, None) => true,
        (only, not) => shows_in(
            &only.map(list).unwrap_or_default(),
            &not.map(list).unwrap_or_default(),
            &env.desktops,
        ),
    };
    Some(DesktopApp {
        id: id.to_string(),
        generic_name: string(Key::GenericName),
        keywords: fields.get(Key::Keywords).map(list).unwrap_or_default(),
        terminal_emulator: fields
            .get(Key::Categories)
            .is_some_and(|c| c.split(';').any(|c| c == "TerminalEmulator")),
        exec,
        icon,
        startup_wm_class: string(Key::StartupWmClass),
        path: path.to_path_buf(),
        dbus_activatable,
        terminal: fields.boolean(Key::Terminal),
        no_display: fields.boolean(Key::NoDisplay) || !shown,
        terminal_arg_exec: string(Key::TerminalArgExec),
        name,
    })
}

/// What `%i`, `%c` and `%k` in a command expand to.
pub struct Codes<'a> {
    /// `Icon`: `%i` becomes `--icon <icon>`, or nothing without one.
    pub icon: Option<&'a str>,
    /// The translated `Name`, for `%c`.
    pub name: &'a str,
    /// The desktop file, for `%k`.
    pub file: &'a Path,
}

/// Turns an `Exec` value into an argv: `%i`, `%c` and `%k` expanded, the
/// file and URL codes (and the deprecated ones) dropped. `None` when the
/// quoting is broken or nothing is left to run.
pub fn exec_argv(exec: &str, codes: &Codes) -> Option<Vec<String>> {
    // Desktop-entry string escapes first.
    let text = unescape(exec);

    // Split into arguments; a quoted `"%f"` is still a field code (it is
    // the whole argument).
    let mut args: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut active = false;
    let mut in_quotes = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if in_quotes {
            match c {
                '"' => in_quotes = false,
                '\\' => match chars.next() {
                    Some(n @ ('"' | '`' | '$' | '\\')) => cur.push(n),
                    Some(n) => {
                        cur.push('\\');
                        cur.push(n);
                    }
                    None => cur.push('\\'),
                },
                _ => cur.push(c),
            }
        } else if c == '"' {
            in_quotes = true;
            active = true;
        } else if c.is_whitespace() {
            if active {
                args.push(std::mem::take(&mut cur));
                active = false;
            }
        } else {
            cur.push(c);
            active = true;
        }
    }
    if in_quotes {
        return None;
    }
    if active {
        args.push(cur);
    }

    let argv: Vec<String> = args
        .iter()
        .flat_map(|arg| expand_codes(arg, codes))
        .collect();
    (!argv.is_empty()).then_some(argv)
}

/// One argument with its field codes expanded: `%i` (only alone) to two
/// arguments, `%c` and `%k` to their values, `%%` to `%`. The file and URL
/// codes (alone) leave nothing; other codes are removed.
fn expand_codes(arg: &str, codes: &Codes) -> Vec<String> {
    match arg {
        "%i" => {
            return codes
                .icon
                .map(|icon| vec!["--icon".to_string(), icon.to_string()])
                .unwrap_or_default();
        }
        "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {
            return Vec::new();
        }
        _ => {}
    }
    let mut out = String::new();
    let mut chars = arg.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some('c') => out.push_str(codes.name),
            Some('k') => out.push_str(&codes.file.to_string_lossy()),
            _ => {}
        }
    }
    vec![out]
}

/// XDG data directories, highest priority first.
pub fn data_dirs(var: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let non_empty = |name: &str| var(name).filter(|v| !v.is_empty());
    let mut dirs = Vec::new();
    if let Some(home) = non_empty("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(home));
    } else if let Some(home) = non_empty("HOME") {
        dirs.push(Path::new(&home).join(".local/share"));
    }
    let system = non_empty("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(
        system
            .split(':')
            .filter(|d| !d.is_empty())
            .map(PathBuf::from),
    );
    // The spec's dirs are absolute; a relative one would depend on where
    // the launcher happens to run.
    dirs.retain(|d| d.is_absolute());
    dirs
}

/// Installed applications from `<dir>/applications` of each data dir, the
/// ones the lists leave out included, A-Z. Of entries with the same desktop
/// file ID, the first data dir's wins, even when it is `Hidden` or invalid.
pub fn scan(data_dirs: &[PathBuf], env: &EntryEnv) -> Vec<DesktopApp> {
    scan_dirs(data_dirs, env).0
}

/// [`scan`], and every directory the entries were looked for in (each data
/// dir's `applications` and its subdirectories), for watching.
pub(crate) fn scan_dirs(data_dirs: &[PathBuf], env: &EntryEnv) -> (Vec<DesktopApp>, Vec<PathBuf>) {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    let mut dirs = Vec::new();
    // One buffer for every file.
    let mut contents = String::new();
    for dir in data_dirs {
        let root = dir.join("applications");
        let mut files = Vec::new();
        let at = dirs.len();
        if !collect(&root, 0, &mut files, &mut dirs) {
            continue;
        }
        dirs.insert(at, root.clone());
        files.sort();
        for file in files {
            let Ok(rel) = file.strip_prefix(&root) else {
                continue;
            };
            let id = rel.to_string_lossy().replace('/', "-");
            if !seen.insert(id.clone()) {
                continue;
            }
            contents.clear();
            if fs::File::open(&file)
                .and_then(|mut f| f.read_to_string(&mut contents))
                .is_err()
            {
                continue;
            }
            apps.extend(parse(&id, &file, &contents, env));
        }
    }
    apps.sort_by_cached_key(|a| a.name.to_lowercase());
    (apps, dirs)
}

/// Deepest directory nesting walked; symlinked dirs are followed, so this
/// also bounds a symlink loop.
const MAX_DEPTH: usize = 8;

/// The `.desktop` files under `dir` into `files`, and its subdirectories
/// into `dirs`; whether `dir` could be read.
fn collect(dir: &Path, depth: usize, files: &mut Vec<PathBuf>, dirs: &mut Vec<PathBuf>) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let Ok(read) = fs::read_dir(dir) else {
        return false;
    };
    for entry in read.flatten() {
        // The listing's own type, so only symlinks cost a stat.
        let Ok(mut kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_symlink() {
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            kind = meta.file_type();
        }
        if kind.is_dir() {
            dirs.push(path.clone());
            collect(&path, depth + 1, files, dirs);
        } else if path.extension().is_some_and(|e| e == "desktop") {
            files.push(path);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> EntryEnv {
        EntryEnv {
            locales: locale_keys("de_DE.UTF-8"),
            desktops: vec!["mechanix".into()],
            installed: |program| program != "missing",
        }
    }

    fn read(text: &str) -> Option<DesktopApp> {
        parse("foo.desktop", Path::new("/a/foo.desktop"), text, &env())
    }

    fn argv(exec: &str) -> Option<Vec<String>> {
        let codes = Codes {
            icon: Some("foo"),
            name: "Foo",
            file: Path::new("/a/foo.desktop"),
        };
        exec_argv(exec, &codes)
    }

    fn s(v: &[&str]) -> Option<Vec<String>> {
        Some(v.iter().map(|x| x.to_string()).collect())
    }

    #[test]
    fn exec_drops_file_codes() {
        assert_eq!(
            argv("chromium-browser --incognito %U"),
            s(&["chromium-browser", "--incognito"])
        );
    }

    #[test]
    fn exec_expands_icon_name_and_file() {
        assert_eq!(
            argv("app %i --class=%c %k"),
            s(&["app", "--icon", "foo", "--class=Foo", "/a/foo.desktop"])
        );
        let codes = Codes {
            icon: None,
            name: "Foo",
            file: Path::new("/a/foo.desktop"),
        };
        assert_eq!(exec_argv("app %i", &codes), s(&["app"]));
    }

    #[test]
    fn exec_handles_quotes() {
        assert_eq!(
            argv(r#""/opt/My App/run" --title "a \"b\"" %f"#),
            s(&["/opt/My App/run", "--title", r#"a "b""#])
        );
    }

    #[test]
    fn exec_percent_escape() {
        assert_eq!(argv("echo 100%%"), s(&["echo", "100%"]));
    }

    #[test]
    fn exec_rejects_bad_input() {
        assert_eq!(argv(r#"run "unterminated"#), None);
        assert_eq!(argv("%U"), None);
    }

    const GOOD: &str = "[Desktop Entry]\nType=Application\nName=Foo\nExec=foo %U\nIcon=foo\n";

    #[test]
    fn parse_accepts_application() {
        let p = read(GOOD).unwrap();
        assert_eq!(p.name, "Foo");
        assert_eq!(p.exec, vec!["foo"]);
        assert_eq!(p.icon.as_deref(), Some("foo"));
        assert!(!p.no_display && !p.terminal);
    }

    #[test]
    fn names_follow_the_locale() {
        let text = format!("{GOOD}Name[de]=Fu\nName[de_DE]=Fu DE\nName[fr]=Fou\n");
        assert_eq!(read(&text).unwrap().name, "Fu DE");
        let text = format!("{GOOD}Name[de]=Fu\nGenericName=Thing\nGenericName[de]=Ding\n");
        let p = read(&text).unwrap();
        assert_eq!(
            (p.name.as_str(), p.generic_name.as_deref()),
            ("Fu", Some("Ding"))
        );
        let text = format!("{GOOD}Name[fr]=Fou\n");
        assert_eq!(read(&text).unwrap().name, "Foo");
    }

    #[test]
    fn locale_keys_go_from_most_to_least_specific() {
        assert_eq!(
            locale_keys("sr_RS.UTF-8@latin"),
            ["sr_RS@latin", "sr_RS", "sr@latin", "sr"]
        );
        assert_eq!(locale_keys("de"), ["de"]);
        assert!(locale_keys("C.UTF-8").is_empty());
        assert!(locale_keys("POSIX").is_empty());
    }

    #[test]
    fn strings_and_lists_are_unescaped() {
        let text = format!("{GOOD}GenericName=a\\sb\\\\c\nKeywords=one;two\\;three;;\n");
        let p = read(&text).unwrap();
        assert_eq!(p.generic_name.as_deref(), Some("a b\\c"));
        assert_eq!(p.keywords, ["one", "two;three"]);
    }

    #[test]
    fn no_display_and_terminal_entries_are_kept() {
        let p = read(&format!("{GOOD}NoDisplay=true\n")).unwrap();
        assert!(p.no_display);
        let p = read(&format!("{GOOD}Terminal=true\n")).unwrap();
        assert!(p.terminal && !p.no_display);
    }

    #[test]
    fn show_in_follows_the_current_desktop() {
        let shown = |extra: &str| !read(&format!("{GOOD}{extra}\n")).unwrap().no_display;
        assert!(shown("OnlyShowIn=GNOME;mechanix;"));
        assert!(!shown("OnlyShowIn=GNOME;"));
        assert!(!shown("NotShowIn=mechanix;"));
        assert!(shown("NotShowIn=KDE;"));
        // The first desktop either list names decides.
        let multi = EntryEnv {
            desktops: vec!["mechanix".into(), "GNOME".into()],
            ..env()
        };
        let text = format!("{GOOD}NotShowIn=GNOME;\nOnlyShowIn=mechanix;\n");
        assert!(
            !parse("f", Path::new("/f"), &text, &multi)
                .unwrap()
                .no_display
        );
    }

    #[test]
    fn dbus_activatable_needs_no_exec() {
        assert!(!read(GOOD).unwrap().dbus_activatable);
        let text = "[Desktop Entry]\nType=Application\nName=Foo\nDBusActivatable=true\n";
        let p = read(text).unwrap();
        assert!(p.dbus_activatable && p.exec.is_empty());
        assert!(read("[Desktop Entry]\nType=Application\nName=Foo\n").is_none());
    }

    #[test]
    fn startup_wm_class_is_parsed() {
        let p = read(&format!("{GOOD}StartupWMClass=Foo-App\n")).unwrap();
        assert_eq!(p.startup_wm_class.as_deref(), Some("Foo-App"));
        assert_eq!(read(GOOD).unwrap().startup_wm_class, None);
    }

    #[test]
    fn parse_rejects_deleted_missing_and_malformed() {
        assert!(read(&format!("{GOOD}Hidden=true\n")).is_none());
        assert!(read(&format!("{GOOD}TryExec=missing\n")).is_none());
        assert!(read(&format!("{GOOD}TryExec=there\n")).is_some());
        assert!(read(&GOOD.replace("Application", "Link")).is_none());
        assert!(read("[Desktop Entry]\nType=Application\nExec=foo\n").is_none());
    }

    #[test]
    fn parse_reads_only_the_first_entry_group() {
        let text = format!("{GOOD}[Desktop Action x]\nName=Other\nExec=other\n");
        let p = read(&text).unwrap();
        assert_eq!(p.name, "Foo");
        assert_eq!(p.exec, vec!["foo"]);
    }

    #[test]
    fn data_dirs_defaults() {
        let dirs = data_dirs(|k| match k {
            "XDG_DATA_DIRS" => Some("relative:/usr/share".into()),
            "HOME" => Some("/h".into()),
            _ => None,
        });
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/h/.local/share"),
                PathBuf::from("/usr/share")
            ]
        );
        let dirs = data_dirs(|k| (k == "HOME").then(|| "/h".into()));
        assert_eq!(
            dirs[1..],
            [
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share")
            ]
        );
    }

    fn tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("apps-entries-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (path, contents) in files {
            let p = root.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, contents).unwrap();
        }
        root
    }

    #[test]
    fn scan_user_hidden_shadows_system() {
        let root = tree(
            "shadow",
            &[
                (
                    "a/applications/foo.desktop",
                    &format!("{GOOD}Hidden=true\n"),
                ),
                ("b/applications/foo.desktop", GOOD),
                (
                    "b/applications/quiet.desktop",
                    &format!("{GOOD}NoDisplay=true\n"),
                ),
            ],
        );
        let apps = scan(&[root.join("a"), root.join("b")], &env());
        fs::remove_dir_all(&root).unwrap();
        let ids: Vec<_> = apps.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["quiet.desktop"]);
    }

    #[test]
    fn scan_survives_symlink_loop() {
        let root = tree(
            "loop",
            &[(
                "a/applications/ok.desktop",
                "[Desktop Entry]\nType=Application\nName=Ok\nExec=ok\n",
            )],
        );
        let apps_dir = root.join("a/applications");
        std::os::unix::fs::symlink(&apps_dir, apps_dir.join("loop")).unwrap();
        let (apps, dirs) = scan_dirs(&[root.join("a")], &env());
        fs::remove_dir_all(&root).unwrap();
        assert!(apps.iter().any(|a| a.id == "ok.desktop"));
        assert!(
            apps.iter().all(|a| a.id.matches("loop-").count() <= 8),
            "walk went too deep: {:?}",
            apps.iter().map(|a| &a.id).collect::<Vec<_>>()
        );
        assert!(dirs.len() <= 10, "{dirs:?}");
    }

    #[test]
    fn scan_sorts_and_ids_subdirs() {
        let root = tree(
            "sort",
            &[
                (
                    "b/applications/kde/zed.desktop",
                    "[Desktop Entry]\nType=Application\nName=Zed\nExec=zed\n",
                ),
                (
                    "b/applications/alpha.desktop",
                    "[Desktop Entry]\nType=Application\nName=alpha\nExec=alpha\n",
                ),
            ],
        );
        let (apps, dirs) = scan_dirs(&[root.join("b"), root.join("none")], &env());
        fs::remove_dir_all(&root).unwrap();
        let ids: Vec<_> = apps.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["alpha.desktop", "kde-zed.desktop"]);
        assert_eq!(
            dirs,
            [root.join("b/applications"), root.join("b/applications/kde")]
        );
    }
}
