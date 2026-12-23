//! Invoking a card's action, with an activation token so the app's window
//! may take the focus.
//!
//! The token is asked of the compositor first, when it offers them, as the
//! app drawer does when it starts an app. The action goes without one if it
//! doesn't come within [`TOKEN_WAIT`], or the compositor offers none. A
//! freedesktop app is sent `ActivationToken(id, token)` before
//! `ActionInvoked(id, key)`; a portal app's [`PortalActionInvoked`] carries
//! the token.
//!
//! The card is removed once its action is sent, not when it is tapped: its
//! `NotificationClosed` must follow `ActionInvoked`, as an app may forget
//! a notification once it is closed and ignore its action after.
//! Tapping it again meanwhile invokes nothing more. A card removed
//! meanwhile (swiped, cleared, expired or closed by its app) sends its
//! action at once, without the token, before its `NotificationClosed`.

use std::time::Duration;

use mecha_wayland::prelude::*;

use crate::dbus::{DbusSignal, emit_signal};
use crate::dbus_spec::NOTIFIFICATION_DISMISSED;
use crate::notification_store::{Entry, Source};
use crate::notify_signal::NotificationSignal;
use crate::post::PortalActionInvoked;

/// How long an action waits for its activation token before going without.
const TOKEN_WAIT: Duration = Duration::from_millis(500);

/// An action on its way to its app.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Invoked {
    /// `ActionInvoked(id, key)`, sent to the notification's sender.
    Freedesktop {
        id: u32,
        key: String,
        sender: BusName,
    },
    /// Raised for the notification portal to pass on.
    Portal(PortalActionInvoked),
}

/// An action waiting for its activation token.
struct Waiting {
    /// The card it was invoked on, removed once it is sent.
    card: u32,
    request: TokenRequest,
    /// The ring timeout that sends it without the token.
    timeout: Token,
    invoked: Invoked,
}

#[derive(Default)]
struct Invoking {
    waiting: Vec<Waiting>,
    /// Every ring timeout not finished yet, including those whose action
    /// got its token first.
    timeouts: Vec<Token>,
}
impl Resource for Invoking {}

pub(crate) fn install(app: &mut App) {
    app.init_resource::<Invoking>()
        .system(on_token)
        .system(on_timeout);
}

/// What invoking `key` on `entry` sends, and the app ID its token is asked
/// for. `None` when it goes nowhere: a portal card with no such action, or
/// a freedesktop one whose sender isn't known.
pub(crate) fn invocation(entry: &Entry, key: &str) -> Option<(String, Invoked)> {
    match &entry.source {
        Source::Portal { app_id, .. } => {
            let invoked = crate::post::invoked(&entry.source, key)?;
            Some((app_id.clone(), Invoked::Portal(invoked)))
        }
        Source::Freedesktop => {
            let sender = entry.sender.clone()?;
            let notification = &entry.notification;
            let app_id = notification
                .hints
                .as_ref()
                .and_then(|h| h.desktop_entry.clone())
                .unwrap_or_else(|| notification.app_name.clone());
            let invoked = Invoked::Freedesktop {
                id: entry.id,
                key: key.to_owned(),
                sender,
            };
            Some((app_id, invoked))
        }
        Source::Ongoing(_) => None,
    }
}

/// Send `invoked`, asking for an activation token for `app_id` first when
/// the compositor offers them, then remove `card`.
pub(crate) fn invoke(app: &mut App, card: u32, app_id: &str, invoked: Invoked) {
    let already = app.has_resource::<Invoking>()
        && app
            .resource::<Invoking>()
            .waiting
            .iter()
            .any(|w| w.card == card);
    if already {
        return;
    }
    let can_wait = app.has_resource::<Invoking>()
        && app.has_resource::<Toplevels>()
        && app.has_resource::<Wayland>()
        && app.has_resource::<Ring>();
    let request = can_wait
        .then(|| {
            let (toplevels, mut wl) = app.query::<(Res<Toplevels>, ResMut<Wayland>)>();
            toplevels.request_activation_token(&mut wl, app_id)
        })
        .flatten();
    let Some(request) = request else {
        return send(app, card, invoked, None);
    };
    let timeout = app.resource_mut::<Ring>().timeout(TOKEN_WAIT);
    let mut invoking = app.resource_mut::<Invoking>();
    invoking.timeouts.push(timeout);
    invoking.waiting.push(Waiting {
        card,
        request,
        timeout,
        invoked,
    });
}

/// The token is here: send the action with it.
fn on_token(app: &mut App, e: &ActivationToken) {
    let waiting = {
        let mut invoking = app.resource_mut::<Invoking>();
        let Some(at) = invoking.waiting.iter().position(|w| w.request == e.request) else {
            return;
        };
        invoking.waiting.swap_remove(at)
    };
    send(app, waiting.card, waiting.invoked, Some(e.token.clone()));
}

/// The token is late: send the action without it.
fn on_timeout(app: &mut App, e: &IoEvent) {
    let waiting = {
        let (mut invoking, mut ring) = app.query::<(ResMut<Invoking>, ResMut<Ring>)>();
        let Some(at) = invoking.timeouts.iter().position(|t| *t == e.token) else {
            return;
        };
        invoking.timeouts.swap_remove(at);
        let _ = ring.finish(e.token);
        let Some(at) = invoking.waiting.iter().position(|w| w.timeout == e.token) else {
            return;
        };
        invoking.waiting.swap_remove(at)
    };
    tracing::warn!("notifications: no activation token came, invoking the action without one");
    send(app, waiting.card, waiting.invoked, None);
}

/// `card` is being removed: send its action now if it waits for a token,
/// without one, so it comes before the card's `NotificationClosed`.
pub(crate) fn flush(app: &mut App, card: u32) {
    if !app.has_resource::<Invoking>() {
        return;
    }
    let waiting = {
        let mut invoking = app.resource_mut::<Invoking>();
        let Some(at) = invoking.waiting.iter().position(|w| w.card == card) else {
            return;
        };
        invoking.waiting.swap_remove(at)
    };
    deliver(app, waiting.invoked, None);
}

/// Send `invoked` to its app, with `token` unless it is empty, then
/// remove `card`.
fn send(app: &mut App, card: u32, invoked: Invoked, token: Option<String>) {
    deliver(app, invoked, token);
    app.signal(NotificationSignal::RemoveNotification(
        card,
        NOTIFIFICATION_DISMISSED,
    ));
}

/// Send `invoked` to its app, with `token` unless it is empty.
fn deliver(app: &mut App, invoked: Invoked, token: Option<String>) {
    let token = token.filter(|t| !t.is_empty());
    match invoked {
        Invoked::Freedesktop { id, key, sender } => {
            if let Some(token) = token {
                emit_signal(app, &DbusSignal::ActivationToken(sender.clone(), id, token));
            }
            emit_signal(app, &DbusSignal::ActionInvoked(sender, id, key));
        }
        Invoked::Portal(mut invoked) => {
            invoked.activation_token = token;
            app.signal(invoked);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The portal actions raised, in order.
    #[derive(Default)]
    struct Raised(Vec<PortalActionInvoked>);
    impl Resource for Raised {}

    /// The cards removed, in order.
    #[derive(Default)]
    struct Removed(Vec<u32>);
    impl Resource for Removed {}

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Raised>()
            .init_resource::<Removed>()
            .system(|app: &mut App, e: &PortalActionInvoked| {
                app.resource_mut::<Raised>().0.push(e.clone());
            })
            .system(|app: &mut App, e: &NotificationSignal| {
                if let NotificationSignal::RemoveNotification(id, _) = e {
                    app.resource_mut::<Removed>().0.push(*id);
                }
            });
        app
    }

    fn portal() -> Invoked {
        Invoked::Portal(PortalActionInvoked {
            app_id: "org.example.Chat".into(),
            id: "msg-1".into(),
            action: "app.open".into(),
            target: None,
            activation_token: None,
            response: None,
        })
    }

    fn raised(app: &mut App, token: Option<&str>) -> Vec<Option<String>> {
        send(app, 7, portal(), token.map(str::to_owned));
        app.tick();
        std::mem::take(&mut app.resource_mut::<Raised>().0)
            .into_iter()
            .map(|e| e.activation_token)
            .collect()
    }

    #[test]
    fn a_portal_action_carries_its_token() {
        let mut app = app();
        assert_eq!(raised(&mut app, Some("tok-1")), [Some("tok-1".into())]);
    }

    #[test]
    fn a_portal_action_without_a_token_goes_without() {
        let mut app = app();
        assert_eq!(raised(&mut app, None), [None]);
        assert_eq!(raised(&mut app, Some("")), [None]);
    }

    #[test]
    fn with_no_compositor_the_action_goes_at_once() {
        let mut app = app();
        app.init_resource::<Invoking>();
        invoke(&mut app, 7, "org.example.Chat", portal());
        app.tick();
        assert_eq!(app.resource::<Raised>().0.len(), 1);
        assert!(app.resource::<Invoking>().waiting.is_empty());
    }

    /// Two token requests, as a fake compositor's toplevels make them: the
    /// first is the waiting action's, the second another's. The same two
    /// every call.
    fn requests() -> [TokenRequest; 2] {
        let mut f = wayland::fake::Fake::new(
            &[
                ("wl_seat", 9),
                ("zwlr_foreign_toplevel_manager_v1", 3),
                ("xdg_activation_v1", 1),
            ],
            |m| m.bind::<wayland::prelude::WlSeat>(),
        );
        f.app.add_module(ToplevelsModule);
        f.turn();
        let (toplevels, mut wl) = f.app.query::<(Res<Toplevels>, ResMut<Wayland>)>();
        [(); 2].map(|_| {
            toplevels
                .request_activation_token(&mut wl, "org.example.Chat")
                .expect("the fake offers tokens")
        })
    }

    /// Card 7's portal action, waiting for the first of [`requests`], with
    /// ring timeout 1 to send it without.
    fn waiting() -> App {
        let mut app = app();
        install(&mut app);
        app.insert_resource(Ring::new(8));
        {
            let mut invoking = app.resource_mut::<Invoking>();
            invoking.timeouts.push(Token::from_raw(1));
            invoking.waiting.push(Waiting {
                card: 7,
                request: requests()[0],
                timeout: Token::from_raw(1),
                invoked: portal(),
            });
        }
        app
    }

    /// The token for the `n`th of [`requests`] came.
    fn token_came(app: &mut App, n: usize, token: &str) {
        app.signal(ActivationToken {
            request: requests()[n],
            token: token.into(),
        });
        app.tick();
        app.tick();
    }

    fn timed_out(app: &mut App) {
        const ETIME: i32 = -62;
        app.signal(IoEvent {
            token: Token::from_raw(1),
            result: ETIME,
        });
        app.tick();
        app.tick();
    }

    /// The tokens of the actions raised so far, and the cards removed.
    fn sent(app: &mut App) -> (Vec<Option<String>>, Vec<u32>) {
        let raised = std::mem::take(&mut app.resource_mut::<Raised>().0);
        let removed = std::mem::take(&mut app.resource_mut::<Removed>().0);
        let tokens = raised.into_iter().map(|e| e.activation_token).collect();
        (tokens, removed)
    }

    #[test]
    fn the_token_sends_the_waiting_action_with_it() {
        let mut app = waiting();
        assert_eq!(sent(&mut app), (vec![], vec![]));
        token_came(&mut app, 0, "tok-1");
        assert_eq!(sent(&mut app), (vec![Some("tok-1".into())], vec![7]));
        assert!(app.resource::<Invoking>().waiting.is_empty());
    }

    #[test]
    fn a_late_token_sends_the_action_without_one() {
        let mut app = waiting();
        timed_out(&mut app);
        assert_eq!(sent(&mut app), (vec![None], vec![7]));
        let invoking = app.resource::<Invoking>();
        assert!(invoking.waiting.is_empty() && invoking.timeouts.is_empty());
    }

    #[test]
    fn a_token_after_the_timeout_sends_nothing_more() {
        let mut app = waiting();
        timed_out(&mut app);
        sent(&mut app);
        token_came(&mut app, 0, "tok-1");
        assert_eq!(sent(&mut app), (vec![], vec![]));
    }

    #[test]
    fn the_timeout_after_the_token_sends_nothing_more() {
        let mut app = waiting();
        token_came(&mut app, 0, "tok-1");
        sent(&mut app);
        timed_out(&mut app);
        assert_eq!(sent(&mut app), (vec![], vec![]));
        assert!(app.resource::<Invoking>().timeouts.is_empty());
    }

    #[test]
    fn another_requests_token_is_not_this_actions() {
        let mut app = waiting();
        token_came(&mut app, 1, "tok-2");
        assert_eq!(sent(&mut app), (vec![], vec![]));
        assert_eq!(app.resource::<Invoking>().waiting.len(), 1);
    }

    #[test]
    fn tapping_again_while_waiting_invokes_nothing_more() {
        let mut app = waiting();
        invoke(&mut app, 7, "org.example.Chat", portal());
        app.tick();
        assert_eq!(sent(&mut app), (vec![], vec![]));
        assert_eq!(app.resource::<Invoking>().waiting.len(), 1);

        token_came(&mut app, 0, "tok-1");
        assert_eq!(sent(&mut app), (vec![Some("tok-1".into())], vec![7]));
    }

    #[test]
    fn a_card_removed_while_waiting_sends_its_action_at_once() {
        let mut app = waiting();
        flush(&mut app, 8);
        app.tick();
        assert_eq!(sent(&mut app), (vec![], vec![]));

        flush(&mut app, 7);
        app.tick();
        assert_eq!(sent(&mut app), (vec![None], vec![]));
        assert!(app.resource::<Invoking>().waiting.is_empty());

        token_came(&mut app, 0, "tok-1");
        timed_out(&mut app);
        assert_eq!(sent(&mut app), (vec![], vec![]));
    }

    #[test]
    fn a_sent_action_removes_its_card() {
        let mut app = app();
        raised(&mut app, Some("tok-1"));
        assert_eq!(app.resource::<Removed>().0, [7]);
    }

    fn entry(source: Source, sender: Option<&str>, desktop_entry: Option<&str>) -> Entry {
        let mut notification = crate::notify::Notification {
            app_name: "Chat".into(),
            ..Default::default()
        };
        notification.hints = desktop_entry.map(|d| crate::hints::Hints {
            desktop_entry: Some(d.into()),
            ..Default::default()
        });
        Entry {
            id: 7,
            received_time: std::time::SystemTime::UNIX_EPOCH,
            sender: sender.map(|s| BusName::new(s).unwrap()),
            notification,
            source,
        }
    }

    #[test]
    fn a_freedesktop_action_goes_to_its_sender() {
        let e = entry(Source::Freedesktop, Some(":1.42"), Some("org.example.Chat"));
        let (app_id, invoked) = invocation(&e, "default").unwrap();
        assert_eq!(app_id, "org.example.Chat");
        assert_eq!(
            invoked,
            Invoked::Freedesktop {
                id: 7,
                key: "default".into(),
                sender: BusName::new(":1.42").unwrap(),
            }
        );
    }

    #[test]
    fn a_freedesktop_token_is_for_the_app_name_without_a_desktop_entry() {
        let e = entry(Source::Freedesktop, Some(":1.42"), None);
        assert_eq!(invocation(&e, "default").unwrap().0, "Chat");
    }

    #[test]
    fn a_freedesktop_action_with_no_sender_goes_nowhere() {
        let e = entry(Source::Freedesktop, None, None);
        assert_eq!(invocation(&e, "default"), None);
    }

    #[test]
    fn a_portal_token_is_for_its_app_id() {
        let source = Source::Portal {
            app_id: "org.example.Chat".into(),
            id: "msg-1".into(),
            actions: Vec::new(),
            default_action: Some(crate::notification_store::PortalAction {
                action: "app.open".into(),
                target: None,
            }),
            reply: None,
        };
        let e = entry(source, None, None);
        let (app_id, invoked) = invocation(&e, "default").unwrap();
        assert_eq!(app_id, "org.example.Chat");
        assert!(matches!(invoked, Invoked::Portal(p) if p.action == "app.open"));
        assert_eq!(invocation(&e, "0"), None);
    }

    fn freedesktop_signals(token: Option<&str>) -> Vec<(String, Option<String>, (u32, String))> {
        let mut bus = dbus::fake::FakeBus::new();
        bus.turn();
        bus.received();
        let invoked = Invoked::Freedesktop {
            id: 7,
            key: "default".into(),
            sender: BusName::new(":1.42").unwrap(),
        };
        send(&mut bus.app, 7, invoked, token.map(str::to_owned));
        bus.turn();
        bus.received()
            .into_iter()
            .map(|m| {
                (
                    m.member().unwrap().as_str().to_owned(),
                    m.destination().map(|d| d.as_str().to_owned()),
                    m.body::<(u32, String)>().unwrap(),
                )
            })
            .collect()
    }

    /// The members of the signals the panel sends when `removing` a shown
    /// freedesktop card whose action waits for its token.
    fn removing_a_waiting_card(removing: fn(u32) -> NotificationSignal) -> Vec<String> {
        let mut bus = dbus::fake::FakeBus::new();
        crate::tests::responsive::install(&mut bus.app);
        crate::tests::sources::show_panel(&mut bus.app);
        install(&mut bus.app);
        let notification = crate::notify::Notification {
            app_name: "Chat".into(),
            summary: "msg".into(),
            ..Default::default()
        };
        crate::notify::append_notifications(
            &mut bus.app,
            &crate::notify::Notify {
                replaces_id: None,
                notification,
            },
        );
        bus.turn();
        let card = bus
            .app
            .resource::<crate::notification_store::NotificationStore>()
            .entries["Chat"][0]
            .id;
        bus.app.resource_mut::<Invoking>().waiting.push(Waiting {
            card,
            request: requests()[0],
            timeout: Token::from_raw(1),
            invoked: Invoked::Freedesktop {
                id: card,
                key: "default".into(),
                sender: BusName::new(":1.42").unwrap(),
            },
        });
        bus.received();

        bus.app.signal(removing(card));
        bus.turn();
        bus.received()
            .into_iter()
            .map(|m| m.member().unwrap().as_str().to_owned())
            .collect()
    }

    #[test]
    fn a_removed_waiting_card_sends_its_action_before_its_close() {
        let removals: [fn(u32) -> NotificationSignal; 3] = [
            |card| NotificationSignal::RemoveNotification(card, NOTIFIFICATION_DISMISSED),
            |_| NotificationSignal::CloseAllNotifications,
            |_| NotificationSignal::CloseGroupNotifications("Chat".into()),
        ];
        for removing in removals {
            assert_eq!(
                removing_a_waiting_card(removing),
                ["ActionInvoked", "NotificationClosed"]
            );
        }
    }

    #[test]
    fn a_freedesktop_token_goes_to_the_sender_before_the_action() {
        let sender = Some(":1.42".to_owned());
        assert_eq!(
            freedesktop_signals(Some("tok-1")),
            [
                (
                    "ActivationToken".into(),
                    sender.clone(),
                    (7, "tok-1".into())
                ),
                ("ActionInvoked".into(), sender, (7, "default".into())),
            ]
        );
    }

    #[test]
    fn a_freedesktop_action_without_a_token_is_sent_alone() {
        assert_eq!(
            freedesktop_signals(None),
            [(
                "ActionInvoked".into(),
                Some(":1.42".to_owned()),
                (7, "default".into())
            )]
        );
    }
}
