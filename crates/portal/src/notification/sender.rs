//! The app sending a notification, found by its ID among the installed
//! apps, those the drawer leaves out included: its name labels its cards'
//! group. Its icon is the card's to draw (see `notifications::card_icon`).

use apps::Registry;
use mecha_wayland::prelude::*;

/// An installed app, as its notifications show it.
pub(super) struct Sender {
    pub(super) name: String,
}

/// The app `app_id` names; `None` for an empty ID or an app that is not
/// installed.
pub(super) fn find(app: &App, app_id: &str) -> Option<Sender> {
    if app_id.is_empty() || !app.has_resource::<Registry>() {
        return None;
    }
    let id = format!("{app_id}.desktop");
    let registry = app.resource::<Registry>();
    let entry = registry.entries().iter().find(|e| e.id == id)?;
    Some(Sender {
        name: entry.name.clone(),
    })
}

#[cfg(test)]
pub(super) mod tests {
    use apps::DesktopApp;

    use super::*;

    /// The one installed app: `org.example.Chat`, named "Chat".
    pub(crate) const CHAT: &str = "org.example.Chat";

    /// `CHAT` installed, and an app the drawer leaves out.
    pub(crate) fn registry() -> Registry {
        let entry = |id: &str, name: &str, no_display| DesktopApp {
            id: format!("{id}.desktop"),
            name: name.into(),
            exec: vec!["chat".into()],
            icon: Some("chat".into()),
            no_display,
            ..Default::default()
        };
        Registry::fixture(
            vec![
                entry(CHAT, "Chat", false),
                entry("org.example.Quiet", "Quiet", true),
            ],
            Vec::new(),
        )
    }

    fn app() -> App {
        let mut app = App::new();
        app.insert_resource(registry());
        app
    }

    #[test]
    fn an_installed_app_has_its_name() {
        assert_eq!(find(&app(), CHAT).unwrap().name, "Chat");
    }

    #[test]
    fn an_app_the_drawer_leaves_out_is_found() {
        assert_eq!(find(&app(), "org.example.Quiet").unwrap().name, "Quiet");
    }

    #[test]
    fn an_empty_or_unknown_id_is_no_app() {
        let app = app();
        assert!(find(&app, "").is_none());
        assert!(find(&app, "org.example.Missing").is_none());
        assert!(find(&app, "org.example").is_none());
        assert!(find(&App::new(), CHAT).is_none());
    }
}
