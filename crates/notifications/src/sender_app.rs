//! The installed app that sent a notification, for its card's icon: the
//! one its `desktop-entry` hint names (the portal's app ID is passed as
//! one), or else the one whose process owns the sender's bus name, found
//! among the running apps or by its systemd unit. Looked for once per
//! notification, until found.

use apps::{Registry, match_entry};
use mecha_wayland::prelude::*;

use crate::card_icon;
use crate::notification_store::{NotificationStore, Source};
use crate::notify_signal::NotificationSignal;

const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// The process calls pending, each for the notification it was asked for.
#[derive(Default)]
struct Asking(Vec<(CallId, u32)>);
impl Resource for Asking {}

pub(crate) fn install(app: &mut App) {
    if app.has_resource::<Asking>() {
        return;
    }
    app.init_resource::<Asking>()
        .system(|app: &mut App, e: &NotificationSignal| match e {
            NotificationSignal::AddNotification(id, _)
            | NotificationSignal::UpdateNotification(id) => identify(app, *id),
            _ => {}
        })
        .system(on_reply);
}

/// Find notification `id`'s app, if not found yet.
fn identify(app: &mut App, id: u32) {
    if !app.has_resource::<Registry>() {
        return;
    }
    let Some(entry) = app.resource::<NotificationStore>().get(id) else {
        return;
    };
    if entry.entry_icon.is_some() {
        return;
    }
    let named = entry
        .notification
        .hints
        .as_ref()
        .and_then(|h| h.desktop_entry.clone());
    let sender = matches!(entry.source, Source::Freedesktop)
        .then(|| entry.sender.clone())
        .flatten();
    if let Some(icon) = named.and_then(|name| icon_of(app.resource::<Registry>(), &name)) {
        found(app, id, icon);
        return;
    }
    let Some(sender) = sender.filter(|_| app.has_resource::<DBus>()) else {
        return;
    };
    let call =
        MethodCall::new(BUS, BUS_PATH, BUS, "GetConnectionUnixProcessID").body(&(sender.as_str(),));
    let asked = app
        .resource_mut::<DBus>()
        .bus(BusId::Session)
        .map(|mut bus| bus.send(call));
    if let Some(call) = asked {
        app.resource_mut::<Asking>().0.push((call, id));
    }
}

fn on_reply(app: &mut App, e: &MethodReply) {
    let id = {
        let mut asking = app.resource_mut::<Asking>();
        let Some(at) = asking.0.iter().position(|(call, _)| *call == e.call) else {
            return;
        };
        asking.0.swap_remove(at).1
    };
    let Ok((pid,)) = e
        .result
        .as_ref()
        .map_err(drop)
        .and_then(|r| r.body::<(u32,)>().map_err(drop))
    else {
        return;
    };
    if let Some(icon) = icon_of_process(app.resource::<Registry>(), pid) {
        found(app, id, icon);
    }
}

/// The `Icon=` of the entry `app_id` names.
fn icon_of(registry: &Registry, app_id: &str) -> Option<String> {
    let entries = registry.entries();
    entries[match_entry(app_id, entries)?].icon.clone()
}

/// The `Icon=` of the app process `pid` belongs to: a running app's, or
/// the one its own systemd unit is for.
fn icon_of_process(registry: &Registry, pid: u32) -> Option<String> {
    let running = registry
        .apps()
        .iter()
        .find(|a| a.pids.contains(&pid))
        .and_then(|a| a.entry);
    if let Some(entry) = running {
        return registry.entries().get(entry)?.icon.clone();
    }
    let app_id = apps::unit_app_id(&apps::app_unit(pid)?)?;
    icon_of(registry, &app_id)
}

fn found(app: &mut App, id: u32, icon: String) {
    if let Some(entry) = app.resource_mut::<NotificationStore>().get_mut(id) {
        entry.entry_icon = Some(icon);
    }
    card_icon::refetch(app, Some(id));
}

#[cfg(test)]
mod tests {
    use apps::{AppKey, DesktopApp, RunningApp};

    use super::*;
    use crate::hints::Hints;
    use crate::notify::Notification;

    fn registry() -> Registry {
        let chat = DesktopApp {
            id: "org.example.Chat.desktop".into(),
            name: "Chat".into(),
            icon: Some("chat".into()),
            no_display: true,
            ..Default::default()
        };
        let running = RunningApp {
            key: AppKey::Entry("org.example.Chat.desktop".into()),
            entry: Some(0),
            windows: Vec::new(),
            dialogs: Vec::new(),
            modal: false,
            pids: vec![4242],
            front: ToplevelId::from_raw(1),
            last_used: 0,
            title: String::new(),
        };
        Registry::fixture(vec![chat], vec![running])
    }

    #[test]
    fn the_desktop_entry_hint_names_the_app() {
        let mut app = App::new();
        app.insert_resource(registry());
        app.init_resource::<NotificationStore>();
        install(&mut app);
        let notification = Notification {
            hints: Some(Hints {
                desktop_entry: Some("org.example.Chat".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let id = app
            .resource_mut::<NotificationStore>()
            .add(notification, Source::Freedesktop);
        app.signal(NotificationSignal::AddNotification(id, String::new()));
        app.flush();
        let store = app.resource::<NotificationStore>();
        assert_eq!(store.get(id).unwrap().entry_icon.as_deref(), Some("chat"));
    }

    #[test]
    fn a_running_apps_process_is_that_app() {
        let registry = registry();
        assert_eq!(icon_of_process(&registry, 4242).as_deref(), Some("chat"));
        assert_eq!(
            icon_of(&registry, "org.example.Chat").as_deref(),
            Some("chat")
        );
        assert_eq!(icon_of(&registry, "org.example.Other"), None);
    }
}
