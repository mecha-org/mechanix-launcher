//! Notifications keyed by their app's ID and an ID the app chose, as the
//! notification portal sends them.
//!
//! Posting under a key already shown updates that card in place;
//! withdrawing removes it. Neither, nor closing such a card, is announced
//! on `org.freedesktop.Notifications`. Pressing one of its buttons,
//! tapping it when it has a default action, or sending a reply when it
//! has a reply action, raises [`PortalActionInvoked`] instead.

use std::time::SystemTime;

use mecha_wayland::prelude::*;

use crate::actions::{DEFAULT, INLINE_REPLY};
use crate::dbus_spec::NOTIFICATIONS_CLOSED;
use crate::notification_store::{NotificationStore, PortalAction, Source};
use crate::notify::Notification;
use crate::notify_signal::NotificationSignal;

/// Show `notification` as `app_id`'s `id`. Its action keys are indexes
/// into `actions`, [`DEFAULT`] for `default_action`, and [`INLINE_REPLY`]
/// for `reply`.
pub struct PostNotification {
    pub app_id: String,
    pub id: String,
    pub notification: Notification,
    pub actions: Vec<PortalAction>,
    pub default_action: Option<PortalAction>,
    pub reply: Option<PortalAction>,
}

impl Signal for PostNotification {}

/// Remove `app_id`'s `id`, if it is shown.
pub struct WithdrawNotification {
    pub app_id: String,
    pub id: String,
}

impl Signal for WithdrawNotification {}

/// A button of `app_id`'s `id` was pressed, the card tapped, or a reply
/// sent: `action`, with `target`, and the reply's text as `response`.
#[derive(Debug, Clone, PartialEq)]
pub struct PortalActionInvoked {
    pub app_id: String,
    pub id: String,
    pub action: String,
    pub target: Option<Value>,
    pub activation_token: Option<String>,
    pub response: Option<String>,
}

impl Signal for PortalActionInvoked {}

/// What pressing `key` on a card from `source` asks of its app; `None`
/// for a card not from the portal, or a key it has no action for.
pub(crate) fn invoked(source: &Source, key: &str) -> Option<PortalActionInvoked> {
    let Source::Portal {
        app_id,
        id,
        actions,
        default_action,
        reply,
    } = source
    else {
        return None;
    };
    let pressed = match key {
        DEFAULT => default_action.as_ref()?,
        INLINE_REPLY => reply.as_ref()?,
        _ => actions.get(key.parse::<usize>().ok()?)?,
    };
    Some(PortalActionInvoked {
        app_id: app_id.clone(),
        id: id.clone(),
        action: pressed.action.clone(),
        target: pressed.target.clone(),
        activation_token: None,
        response: None,
    })
}

pub fn on_post(app: &mut App, post: &PostNotification) {
    let shown = app
        .resource::<NotificationStore>()
        .find_portal(&post.app_id, &post.id);
    let source = Source::Portal {
        app_id: post.app_id.clone(),
        id: post.id.clone(),
        actions: post.actions.clone(),
        default_action: post.default_action.clone(),
        reply: post.reply.clone(),
    };
    if let Some(id) = shown {
        if let Some(entry) = app.resource_mut::<NotificationStore>().get_mut(id) {
            entry.notification = post.notification.clone();
            entry.source = source;
            entry.received_time = SystemTime::now();
        }
        app.signal(NotificationSignal::UpdateNotification(id));
        return;
    }
    let id = app
        .resource_mut::<NotificationStore>()
        .add(post.notification.clone(), source);
    app.signal(NotificationSignal::AddNotification(
        id,
        post.notification.app_name.clone(),
    ));
}

pub fn on_withdraw(app: &mut App, withdraw: &WithdrawNotification) {
    let shown = app
        .resource::<NotificationStore>()
        .find_portal(&withdraw.app_id, &withdraw.id);
    if let Some(id) = shown {
        app.signal(NotificationSignal::RemoveNotification(
            id,
            NOTIFICATIONS_CLOSED,
        ));
    }
}
