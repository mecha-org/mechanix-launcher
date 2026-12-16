//! The app sending a notification, found by its ID among the installed
//! apps: its name labels its cards' group, and its icon is theirs.

use std::path::PathBuf;

use apps::{DesktopApp, IconDirs, IconFile, Registry};
use mecha_wayland::prelude::*;

/// Where installed apps and their icons are found.
pub(super) struct Installed {
    pub(super) data_dirs: Vec<PathBuf>,
    pub(super) icon_dirs: IconDirs,
}
impl Resource for Installed {}

/// An installed app, as its notifications show it.
pub(super) struct Sender {
    pub(super) name: String,
    pub(super) icon: Option<IconFile>,
}

/// The app `app_id` names; `None` for an empty ID or an app that is not
/// installed. Its desktop entry comes from
/// the launcher's [`Registry`], or else is read from the data dirs: an
/// app the drawer leaves out (`NoDisplay`, `Terminal`) still sends
/// notifications, and so does one installed since the registry last
/// looked.
pub(super) fn find(app: &App, app_id: &str) -> Option<Sender> {
    if app_id.is_empty() {
        return None;
    }
    let id = format!("{app_id}.desktop");
    let is = |e: &DesktopApp| e.id == id;
    let registered = app
        .has_resource::<Registry>()
        .then(|| {
            app.resource::<Registry>()
                .entries()
                .iter()
                .find(|e| is(e))
                .cloned()
        })
        .flatten();
    let installed = app.resource::<Installed>();
    let entry = registered.or_else(|| apps::lookup(&installed.data_dirs, &id))?;
    let icon = entry
        .icon
        .as_deref()
        .and_then(|i| installed.icon_dirs.find(i));
    Some(Sender {
        name: entry.name,
        icon,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// The one installed app: `org.example.Chat`, named "Chat", with an
    /// SVG icon.
    pub(crate) const CHAT: &str = "org.example.Chat";
    const DESKTOP: &str = "[Desktop Entry]\nType=Application\nName=Chat\nExec=chat\nIcon=chat\n";
    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" fill="#f00"/></svg>"##;

    /// A fresh data dir holding `CHAT` and its icon, as `Installed`.
    pub(crate) fn installed() -> Installed {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("portal-sender-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let apps = d.join("applications");
        let icons = d.join("icons/hicolor/scalable/apps");
        fs::create_dir_all(&apps).unwrap();
        fs::create_dir_all(&icons).unwrap();
        fs::write(apps.join(format!("{CHAT}.desktop")), DESKTOP).unwrap();
        fs::write(icons.join("chat.svg"), SVG).unwrap();
        Installed {
            icon_dirs: IconDirs::new(std::slice::from_ref(&d), None),
            data_dirs: vec![d],
        }
    }

    fn app() -> App {
        let mut app = App::new();
        app.insert_resource(installed());
        app
    }

    #[test]
    fn an_installed_app_has_its_name_and_icon() {
        let sender = find(&app(), CHAT).unwrap();
        assert_eq!(sender.name, "Chat");
        assert!(
            matches!(&sender.icon, Some(IconFile::Svg(p)) if p.ends_with("chat.svg")),
            "{:?}",
            sender.icon
        );
    }

    #[test]
    fn the_registry_is_read_first() {
        let mut app = app();
        let chat = DesktopApp {
            id: format!("{CHAT}.desktop"),
            name: "Chat (registry)".into(),
            exec: vec!["chat".into()],
            icon: None,
            startup_wm_class: None,
            path: PathBuf::from("/nowhere"),
            dbus_activatable: false,
        };
        app.insert_resource(Registry::fixture(vec![chat], Vec::new()));
        let sender = find(&app, CHAT).unwrap();
        assert_eq!(sender.name, "Chat (registry)");
        assert!(sender.icon.is_none());
    }

    #[test]
    fn an_app_the_drawer_leaves_out_is_found() {
        let app = app();
        let dir = &app.resource::<Installed>().data_dirs[0];
        for (id, extra) in [
            ("org.example.Quiet", "NoDisplay"),
            ("org.example.Term", "Terminal"),
        ] {
            let entry =
                DESKTOP.replace("Name=Chat", &format!("Name={id}")) + &format!("{extra}=true\n");
            fs::write(dir.join(format!("applications/{id}.desktop")), entry).unwrap();
            assert_eq!(
                find(&app, id).map(|s| s.name).as_deref(),
                Some(id),
                "{extra}"
            );
        }
    }

    #[test]
    fn an_empty_or_unknown_id_is_no_app() {
        let app = app();
        assert!(find(&app, "").is_none());
        assert!(find(&app, "org.example.Missing").is_none());
        assert!(find(&app, "org.example").is_none());
    }
}
