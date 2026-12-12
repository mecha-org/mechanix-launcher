use crate::actions::{DEFAULT, INLINE_REPLY};
use crate::card::{Card, SnoozeCard, UpdateCard};
use crate::card_list::{AddEntry, CardList, ClearGroup};
use crate::dbus::{DbusSignal, emit_signal};
use crate::dbus_spec::NOTIFIFICATION_DISMISSED;
use crate::group::RemoveCard;
use crate::invoke::Invoked;
use crate::millis::Millis;
use crate::notification_store::{Entry, NotificationStore, Source};
use crate::notifications::NotificationsCenter;
use crate::options_menu::ShowOptionsMenu;
use NotificationSignal::SnoozeNotifiation;
use mecha_wayland::prelude::*;

// this is app wide signal, not the the dbus signal
pub enum NotificationSignal {
    AddNotification(u32, String),
    RemoveNotification(u32, u32),
    UpdateNotification(u32),
    CloseAllNotifications,
    CloseGroupNotifications(String),
    SnoozeNotifiation(u32, u32),
    ShowOptions(u32, Rect),
    ReplyToNotifications(u32, String),
    InvokeAction(u32, String),
}

pub fn notify_signal(app: &mut App, notify_signal: &NotificationSignal) {
    match notify_signal {
        NotificationSignal::AddNotification(id, _) => {
            let Some((list, _)) = app.widgets::<CardList>().next() else {
                return;
            };
            let Some(entry) = app.resource::<NotificationStore>().get(*id).cloned() else {
                return;
            };
            app.emit(AddEntry(entry), list);
        }
        NotificationSignal::UpdateNotification(id) => {
            let Some((card, _)) = app
                .widgets::<Card>()
                .find(|(_, card)| card.notification_id == *id)
            else {
                return;
            };
            let Some(entry) = app.resource::<NotificationStore>().get(*id).cloned() else {
                return;
            };
            app.emit(UpdateCard(entry), card);
        }
        NotificationSignal::RemoveNotification(id, reason) => {
            crate::invoke::flush(app, *id);
            let removed = app.resource_mut::<NotificationStore>().remove(*id);
            let Some((card, _)) = app
                .widgets::<Card>()
                .find(|(_, card)| card.notification_id == *id)
            else {
                return;
            };
            if removed.is_none_or(|e| e.source.announces_close()) {
                emit_signal(app, &DbusSignal::NotificationClosed(*id, *reason));
            }

            if let Some(group) = app.parent(card).and_then(|cards| app.parent(cards)) {
                app.emit(RemoveCard(card), group);
            } else {
                app.remove(card);
            }
        }
        NotificationSignal::CloseAllNotifications => {
            let removed = app.resource_mut::<NotificationStore>().drain();
            for e in &removed {
                crate::invoke::flush(app, e.id);
            }
            let removed_ids = announced(removed);

            let Some((list, _)) = app.widgets::<CardList>().next() else {
                return;
            };
            let cards = app
                .children(list)
                .map(<[NodeId]>::to_vec)
                .unwrap_or_default();
            for card in cards {
                app.remove(card);
            }
            for id in removed_ids {
                emit_signal(
                    app,
                    &DbusSignal::NotificationClosed(id, NOTIFIFICATION_DISMISSED),
                );
            }
        }
        SnoozeNotifiation(id, expiry_timeout) => {
            let Some((card, _)) = app
                .widgets::<Card>()
                .find(|(_, card)| card.notification_id == *id)
            else {
                return;
            };
            app.emit(SnoozeCard(Millis(*expiry_timeout)), card);
        }
        NotificationSignal::ShowOptions(id, anchor) => {
            let Some(menu) = app
                .widgets::<NotificationsCenter>()
                .next()
                .map(|(_, center)| center.menu)
            else {
                return;
            };
            let card = app
                .widgets::<Card>()
                .find(|(_, c)| c.notification_id == *id)
                .map(|(card, _)| NodeId::from(card));
            let mut anchor = *anchor;
            if let Some(card) = card {
                anchor.origin = anchor.origin - scrolled(app, card);
            }
            app.emit(
                ShowOptionsMenu {
                    notification_id: *id,
                    anchor,
                },
                menu,
            );
        }
        NotificationSignal::CloseGroupNotifications(app_name) => {
            let removed = app.resource_mut::<NotificationStore>().remove_app(app_name);
            for e in &removed {
                crate::invoke::flush(app, e.id);
            }
            let removed_ids = announced(removed);

            let Some((list, _)) = app.widgets::<CardList>().next() else {
                return;
            };
            app.emit(ClearGroup(app_name.clone()), list);

            for id in removed_ids {
                emit_signal(
                    app,
                    &DbusSignal::NotificationClosed(id, NOTIFIFICATION_DISMISSED),
                );
            }
        }
        NotificationSignal::ReplyToNotifications(id, text) => {
            // A portal card's reply is its reply action, with the text.
            let portal = app.resource::<NotificationStore>().get(*id).and_then(|e| {
                let Source::Portal { app_id, .. } = &e.source else {
                    return None;
                };
                Some((
                    app_id.clone(),
                    crate::post::invoked(&e.source, INLINE_REPLY),
                ))
            });
            if let Some((app_id, invoked)) = portal {
                match invoked {
                    Some(mut invoked) => {
                        invoked.response = Some(text.clone());
                        crate::invoke::invoke(app, *id, &app_id, Invoked::Portal(invoked));
                    }
                    None => app.signal(NotificationSignal::RemoveNotification(
                        *id,
                        NOTIFIFICATION_DISMISSED,
                    )),
                }
                return;
            }
            emit_signal(app, &DbusSignal::NotificationReplied(*id, text.clone()));
            app.signal(NotificationSignal::RemoveNotification(
                *id,
                NOTIFIFICATION_DISMISSED,
            ));
        }
        NotificationSignal::InvokeAction(id, key) => {
            let store = app.resource::<NotificationStore>();
            let Some(entry) = store.get(*id) else {
                return;
            };
            if key == DEFAULT && !entry.notification.actions.has_default() {
                return;
            }
            let invocation = crate::invoke::invocation(entry, key);
            match invocation {
                Some((app_id, invoked)) => crate::invoke::invoke(app, *id, &app_id, invoked),
                None => app.signal(NotificationSignal::RemoveNotification(
                    *id,
                    NOTIFIFICATION_DISMISSED,
                )),
            }
        }
    }
}

impl Signal for NotificationSignal {}

/// The IDs of the removed `entries` whose closing is announced.
fn announced(entries: Vec<Entry>) -> Vec<u32> {
    entries
        .into_iter()
        .filter(|e| e.source.announces_close())
        .map(|e| e.id)
        .collect()
}

fn scrolled(app: &App, node: NodeId) -> Point {
    std::iter::once(node)
        .chain(app.ancestors(node))
        .filter_map(|n| app.component::<Viewport>(n))
        .fold(Point::new(0.0, 0.0), |sum, v| sum + v.scroll)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notification_store::Source;

    #[test]
    fn only_freedesktop_entries_are_announced() {
        let entry = |id, source| Entry {
            id,
            received_time: std::time::SystemTime::UNIX_EPOCH,
            sender: None,
            notification: Default::default(),
            source,
        };
        let portal = Source::Portal {
            app_id: "org.example.Chat".into(),
            id: "a".into(),
            actions: Vec::new(),
            default_action: None,
            reply: None,
        };
        let entries = vec![
            entry(1, Source::Freedesktop),
            entry(2, portal),
            entry(3, Source::Freedesktop),
        ];
        assert_eq!(announced(entries), [1, 3]);
    }

    #[test]
    fn scrolled_adds_up_every_scrolling_ancestor() {
        let mut app = App::new();
        app.add_module(LayoutModule).add_module(PaintModule);
        let outer = app.spawn(app.root(), div()).id();
        let list = app.spawn(outer, div()).id();
        let card = app.spawn(list, div()).id();
        app.component_mut::<Viewport>(outer).unwrap().scroll = Point::new(0.0, 10.0);
        app.component_mut::<Viewport>(list).unwrap().scroll = Point::new(0.0, 70.0);

        assert_eq!(scrolled(&app, card), Point::new(0.0, 80.0));
    }
}
