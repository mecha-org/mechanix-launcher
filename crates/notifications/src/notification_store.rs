use mecha_wayland::dbus::BusName;
use mecha_wayland::prelude::*;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use crate::hints::Urgency;
use crate::notify::Notification;
use crate::ongoing_dbus::interface::OngoingKind;

type AppName = String;

#[derive(Default)]
pub struct NotificationStore {
    pub entries: HashMap<AppName, Vec<Entry>>,
    pub next_id: u32,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: u32,
    pub received_time: SystemTime,
    // reply goes to only the one's that sends the notifications
    pub sender: Option<BusName>,
    /// The sending app's desktop entry `Icon=`, once the app is known.
    pub entry_icon: Option<String>,
    pub notification: Notification,
    pub source: Source,
}

impl Entry {
    pub fn urgency(&self) -> Urgency {
        let hints = self.notification.hints.as_ref();
        hints.map(|h| h.urgency).unwrap_or_default()
    }

    pub fn expires_after(&self) -> Option<Duration> {
        if !self.urgency().times_out() {
            return None;
        }
        self.notification.expire_timeout.map(|t| t.duration())
    }
}

/// Where a notification came from, which decides who hears of its closing
/// and of its actions.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Sent to `org.freedesktop.Notifications`: its closing and actions are
    /// announced there.
    Freedesktop,
    /// Sent through the notification portal, under the app's own `id`.
    /// The portal has no closed signal: its closing is not announced.
    /// Its card's action keys are indexes into `actions`,
    /// [`DEFAULT`](crate::actions::DEFAULT) for `default_action`, and
    /// [`INLINE_REPLY`](crate::actions::INLINE_REPLY) for `reply`.
    Portal {
        app_id: String,
        id: String,
        actions: Vec<PortalAction>,
        default_action: Option<PortalAction>,
        reply: Option<PortalAction>,
    },
    Ongoing(OngoingKind),
}

/// What a portal card's button asks of its app: an action, and the
/// target to pass it.
#[derive(Clone, Debug, PartialEq)]
pub struct PortalAction {
    pub action: String,
    pub target: Option<Value>,
}

impl Source {
    /// Whether closing it emits `NotificationClosed`.
    pub fn announces_close(&self) -> bool {
        matches!(self, Source::Freedesktop)
    }
}

impl Resource for NotificationStore {}

impl NotificationStore {
    pub fn add(&mut self, notification: Notification, source: Source) -> u32 {
        self.next_id += 1;
        let id = self.next_id;
        self.entries
            .entry(notification.app_name.clone())
            .or_default()
            .push(Entry {
                id,
                received_time: SystemTime::now(),
                sender: None,
                entry_icon: None,
                notification,
                source,
            });
        id
    }

    pub fn get(&self, id: u32) -> Option<&Entry> {
        self.entries.values().flatten().find(|e| e.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Entry> {
        self.entries.values_mut().flatten().find(|e| e.id == id)
    }

    /// The ID of the portal notification `app_id` sent as `id`.
    pub fn find_portal(&self, app_id: &str, id: &str) -> Option<u32> {
        self.entries
            .values()
            .flatten()
            .find(|e| matches!(&e.source, Source::Portal { app_id: a, id: i, .. } if a == app_id && i == id))
            .map(|e| e.id)
    }

    pub fn remove(&mut self, id: u32) -> Option<Entry> {
        let app = self
            .entries
            .iter()
            .find(|(_, group)| group.iter().any(|e| e.id == id))?
            .0
            .clone();
        let group = self.entries.get_mut(&app)?;
        let entry = group.remove(group.iter().position(|e| e.id == id)?);
        if group.is_empty() {
            self.entries.remove(&app);
        }
        Some(entry)
    }

    pub fn remove_app(&mut self, app_name: &str) -> Vec<Entry> {
        self.entries.remove(app_name).unwrap_or_default()
    }

    pub fn drain(&mut self) -> Vec<Entry> {
        self.entries.drain().flat_map(|(_, group)| group).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(app_name: &str) -> Notification {
        Notification {
            app_name: app_name.into(),
            ..Default::default()
        }
    }

    fn portal(id: &str) -> Source {
        Source::Portal {
            app_id: "org.example.Chat".into(),
            id: id.into(),
            actions: Vec::new(),
            default_action: None,
            reply: None,
        }
    }

    #[test]
    fn only_freedesktop_closes_are_announced() {
        assert!(Source::Freedesktop.announces_close());
        assert!(!portal("a").announces_close());
    }

    #[test]
    fn entries_keep_their_source_until_removed() {
        let mut store = NotificationStore::default();
        let chat = store.add(notification("chat"), portal("a"));
        let mail = store.add(notification("mail"), Source::Freedesktop);

        assert_eq!(store.get(chat).unwrap().source, portal("a"));
        let removed = store.remove(mail).unwrap();
        assert_eq!(removed.source, Source::Freedesktop);
    }

    #[test]
    fn clearing_an_app_or_all_returns_the_entries_with_their_sources() {
        let mut store = NotificationStore::default();
        store.add(notification("chat"), portal("a"));
        store.add(notification("chat"), Source::Freedesktop);
        store.add(notification("mail"), portal("b"));

        let mut chat: Vec<_> = store
            .remove_app("chat")
            .into_iter()
            .map(|e| e.source)
            .collect();
        chat.sort_by_key(Source::announces_close);
        assert_eq!(chat, [portal("a"), Source::Freedesktop]);

        let rest: Vec<_> = store.drain().into_iter().map(|e| e.source).collect();
        assert_eq!(rest, [portal("b")]);
        assert!(store.entries.is_empty());
    }
}
