//! What the rows show: each choice's name and icon, from its desktop
//! entry, and their order.

use apps::DesktopApp;

use super::super::Chooser;

/// One row's app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    /// The desktop ID without `.desktop`: the answer when tapped.
    pub(super) id: String,
    /// The entry's name; the ID, for one with no entry.
    pub(super) name: String,
    /// The entry's `Icon`; none shows the generic app icon.
    pub(super) icon: Option<String>,
    /// The app chosen last time for this content type.
    pub(super) last_used: bool,
}

/// `chooser`'s choices, named from `entries`: the last used first, the
/// rest in the frontend's order.
pub(super) fn choices(chooser: &Chooser, entries: &[DesktopApp]) -> Vec<Choice> {
    let mut choices: Vec<Choice> = chooser
        .choices
        .iter()
        .map(|id| {
            let entry = entries
                .iter()
                .find(|e| e.id.strip_suffix(".desktop") == Some(id.as_str()));
            Choice {
                id: id.clone(),
                name: entry.map_or_else(|| id.clone(), |e| e.name.clone()),
                icon: entry.and_then(|e| e.icon.clone()),
                last_used: chooser.last_choice.as_ref() == Some(id),
            }
        })
        .collect();
    // Stable: the others keep their order.
    choices.sort_by_key(|c| !c.last_used);
    choices
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn entry(id: &str, name: &str) -> DesktopApp {
        DesktopApp {
            id: format!("{id}.desktop"),
            name: name.into(),
            exec: vec![id.into()],
            icon: Some(id.into()),
            startup_wm_class: None,
            path: PathBuf::from(format!("/usr/share/applications/{id}.desktop")),
            dbus_activatable: false,
        }
    }

    fn chooser(choices: &[&str], last_choice: Option<&str>) -> Chooser {
        Chooser {
            handle: "/org/freedesktop/portal/desktop/request/1_9/t1".into(),
            app_id: String::new(),
            choices: choices.iter().map(|c| c.to_string()).collect(),
            last_choice: last_choice.map(Into::into),
            content_type: None,
            filename: None,
            uri: None,
        }
    }

    fn ids(choices: &[Choice]) -> Vec<&str> {
        choices.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn a_choice_takes_its_entrys_name_and_icon() {
        let entries = [entry("org.gnome.Loupe", "Image Viewer")];
        let c = choices(&chooser(&["org.gnome.Loupe"], None), &entries);
        assert_eq!(
            c,
            [Choice {
                id: "org.gnome.Loupe".into(),
                name: "Image Viewer".into(),
                icon: Some("org.gnome.Loupe".into()),
                last_used: false,
            }]
        );
    }

    #[test]
    fn a_choice_with_no_entry_shows_by_its_id() {
        let c = choices(&chooser(&["org.example.Gone"], None), &[]);
        assert_eq!(c[0].name, "org.example.Gone");
        assert_eq!(c[0].icon, None);
    }

    #[test]
    fn the_frontends_order_is_kept() {
        let c = choices(&chooser(&["b", "a", "c"], None), &[]);
        assert_eq!(ids(&c), ["b", "a", "c"]);
        assert!(c.iter().all(|c| !c.last_used));
    }

    #[test]
    fn the_last_used_comes_first() {
        let c = choices(&chooser(&["b", "a", "c"], Some("c")), &[]);
        assert_eq!(ids(&c), ["c", "b", "a"]);
        assert_eq!(
            c.iter().map(|c| c.last_used).collect::<Vec<_>>(),
            [true, false, false]
        );
    }

    #[test]
    fn a_last_choice_not_offered_is_not_added() {
        let c = choices(&chooser(&["b", "a"], Some("gone")), &[]);
        assert_eq!(ids(&c), ["b", "a"]);
    }
}
