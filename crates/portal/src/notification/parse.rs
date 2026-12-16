//! An app's notification, as the portal sends it (a vardict), as a card.
//!
//! Read: `title`, `body` (plain text), `markup-body` (shown instead of
//! `body` when both are sent), `priority`, `icon`, `buttons` (the first
//! three with a label and an action; the first whose `purpose` is
//! `im.reply-with-text` opens a field to reply in, and is labelled
//! "Reply" if it has no label) and `default-action` (invoked by a tap,
//! with `default-action-target`). Any other key, and a key of the
//! wrong type, is left out. The sending app gives the card its
//! group's name, and its icon when `icon` names none that can be drawn.
//!
//! Not supported yet, and ignored:
//!
//! - `sound`: nothing in the launcher plays audio; the pulseaudio crate
//!   only follows and sets volume.
//! - `display-hint`: the card has no way to be a banner only
//!   (`transient`), to skip its banner (`tray`), to be kept from being
//!   dismissed (`persistent`), or to be replaced rather than updated
//!   (`show-as-new`). `hide-on-lock-screen` and
//!   `hide-content-on-lock-screen` would do nothing: the lock screen shows
//!   no notifications.
//! - `category`: no category is shown differently from another.
//! - Any other button `purpose`: the card has no buttons drawn by purpose
//!   (a call's accept, decline or hang-up), and does not invoke a
//!   `system.custom-alert` itself. A button without a label is left out,
//!   even when its purpose would name it; a second `im.reply-with-text`
//!   is a plain button.
//!
//! A `high` `priority` is shown as a normal one: a card has three
//! urgencies, and `urgent` takes the critical one. Links in `markup-body`
//! are not followed.

use std::collections::HashMap;

use apps::IconDirs;
use mecha_wayland::prelude::*;
use notifications::actions::{DEFAULT, INLINE_REPLY, NotificationActions};
use notifications::hints::{Hints, Urgency};
use notifications::markup::Markup;
use notifications::notification_store::PortalAction;
use notifications::notify::Notification;
use notifications::post::PostNotification;

use super::icon::{self, unwrapped};
use super::sender::Sender;

/// The most buttons a card shows.
const MAX_BUTTONS: usize = 3;

/// The purpose of a button that opens a field to reply in.
pub(super) const REPLY_WITH_TEXT: &str = "im.reply-with-text";

/// `vardict`, sent by `sender` as its `id`, as the card to post: its
/// notification, what each of its buttons asks of the app (its action key
/// is the index), what a tap asks (its key is [`DEFAULT`]), and what a
/// reply asks (its key is [`INLINE_REPLY`]). A themed icon is looked up
/// in `icon_dirs`.
pub(super) fn notification(
    sender: &Sender,
    app_id: String,
    id: String,
    vardict: &HashMap<String, Value>,
    icon_dirs: &IconDirs,
) -> PostNotification {
    let text = |key: &str| vardict.get(key).and_then(|v| v.get::<String>().ok());
    let body = match (text("markup-body"), text("body")) {
        (Some(markup), _) => Markup::parse(&markup),
        (None, Some(body)) => Markup::plain(&body),
        (None, None) => Markup::default(),
    };
    let image = vardict
        .get("icon")
        .and_then(|v| icon::icon(v, icon_dirs))
        .or_else(|| sender.icon.clone().map(icon::file_image));
    let default_action = text("default-action")
        .filter(|action| !action.is_empty())
        .map(|action| PortalAction {
            action,
            target: vardict.get("default-action-target").map(unwrapped).cloned(),
        });
    let mut keys: Vec<(String, String)> = Vec::new();
    let mut actions = Vec::new();
    let mut reply = None;
    for (label, action, replies) in buttons(vardict) {
        if replies && reply.is_none() {
            keys.push((INLINE_REPLY.into(), label));
            reply = Some(action);
        } else {
            keys.push((actions.len().to_string(), label));
            actions.push(action);
        }
    }
    if default_action.is_some() {
        keys.push((DEFAULT.into(), String::new()));
    }
    let notification = Notification {
        app_name: sender.name.clone(),
        summary: text("title").unwrap_or_default(),
        body,
        image,
        actions: NotificationActions::from_pairs(keys),
        hints: Some(Hints {
            urgency: urgency(text("priority").as_deref()),
            ..Default::default()
        }),
        ..Default::default()
    };
    PostNotification {
        app_id,
        id,
        notification,
        actions,
        default_action,
        reply,
    }
}

/// The first [`MAX_BUTTONS`] buttons with a label and an action, as
/// `(label, action, replies)`: `replies` when its purpose is
/// [`REPLY_WITH_TEXT`], which also names a button that has no label.
fn buttons(vardict: &HashMap<String, Value>) -> Vec<(String, PortalAction, bool)> {
    let Some(Value::Array { items, .. }) = vardict.get("buttons").map(unwrapped) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|button| {
            let Value::Dict { entries, .. } = unwrapped(button) else {
                return None;
            };
            let field = |name: &str| {
                entries
                    .iter()
                    .find(|(k, _)| matches!(k, Value::Str(k) if k == name))
                    .map(|(_, v)| unwrapped(v))
            };
            let replies = matches!(field("purpose"), Some(Value::Str(p)) if p == REPLY_WITH_TEXT);
            let label = match field("label") {
                Some(Value::Str(label)) if !label.is_empty() => label.clone(),
                _ if replies => "Reply".into(),
                _ => return None,
            };
            let Some(Value::Str(action)) = field("action") else {
                return None;
            };
            let action = PortalAction {
                action: action.clone(),
                target: field("target").cloned(),
            };
            (!action.action.is_empty()).then_some((label, action, replies))
        })
        .take(MAX_BUTTONS)
        .collect()
}

/// The portal's four priorities on the three urgencies: `high` is
/// normal, as it is not urgent.
fn urgency(priority: Option<&str>) -> Urgency {
    match priority {
        Some("low") => Urgency::LOW,
        Some("urgent") => Urgency::CRITICAL,
        _ => Urgency::NORMAL,
    }
}

#[cfg(test)]
mod tests {
    use apps::IconFile;
    use notifications::image::Image;

    use super::*;
    use crate::notification::sender::tests::{CHAT, installed};

    fn chat() -> Sender {
        Sender {
            name: "Chat".into(),
            icon: Some(IconFile::Svg("/icons/chat.svg".into())),
        }
    }

    fn parse(entries: &[(&str, Value)]) -> Notification {
        parse_all(entries).notification
    }

    fn with_buttons(entries: &[(&str, Value)]) -> (Notification, Vec<PortalAction>) {
        let post = parse_all(entries);
        (post.notification, post.actions)
    }

    fn parse_all(entries: &[(&str, Value)]) -> PostNotification {
        let vardict = entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        notification(
            &chat(),
            CHAT.into(),
            "msg-1".into(),
            &vardict,
            &installed().icon_dirs,
        )
    }

    fn s(text: &str) -> Value {
        Value::Str(text.into())
    }

    fn urgency_of(n: &Notification) -> Urgency {
        n.hints.clone().unwrap().urgency
    }

    #[test]
    fn title_and_plain_body() {
        let n = parse(&[("title", s("New message")), ("body", s("Use <b> for bold"))]);
        assert_eq!(n.app_name, "Chat");
        assert_eq!(n.summary, "New message");
        assert_eq!(n.body, Markup::plain("Use <b> for bold"));
    }

    #[test]
    fn the_app_icon_is_the_cards_icon() {
        let n = parse(&[]);
        assert!(matches!(&n.image, Some(Image::Path(p)) if p == "/icons/chat.svg"));

        let iconless = Sender {
            name: "Chat".into(),
            icon: None,
        };
        let n = notification(
            &iconless,
            CHAT.into(),
            "msg-1".into(),
            &HashMap::new(),
            &installed().icon_dirs,
        )
        .notification;
        assert!(n.image.is_none());
    }

    fn themed(name: &str) -> Value {
        Value::Struct(vec![
            s("themed"),
            Value::Variant(Box::new(Value::from_typed(&vec![name.to_string()]))),
        ])
    }

    #[test]
    fn the_notifications_own_icon_wins() {
        let n = parse(&[("icon", themed("chat"))]);
        assert!(
            matches!(&n.image, Some(Image::Path(p)) if p.ends_with("hicolor/scalable/apps/chat.svg"))
        );
    }

    #[test]
    fn an_icon_that_cannot_be_drawn_falls_back_to_the_apps() {
        let n = parse(&[("icon", themed("no-such-icon"))]);
        assert!(matches!(&n.image, Some(Image::Path(p)) if p == "/icons/chat.svg"));
    }

    #[test]
    fn markup_body_wins_over_body() {
        let n = parse(&[("body", s("plain")), ("markup-body", s("<b>rich</b>"))]);
        assert_eq!(n.body, Markup::parse("<b>rich</b>"));
    }

    #[test]
    fn variants_are_unwrapped() {
        let n = parse(&[("title", Value::Variant(Box::new(s("Hi"))))]);
        assert_eq!(n.summary, "Hi");
    }

    #[test]
    fn missing_keys_leave_it_empty() {
        let n = parse(&[]);
        assert_eq!(n.summary, "");
        assert_eq!(n.body, Markup::default());
        assert!(matches!(urgency_of(&n), Urgency::NORMAL));
    }

    #[test]
    fn keys_of_the_wrong_type_are_left_out() {
        let n = parse(&[
            ("title", Value::U32(7)),
            ("markup-body", Value::Bool(true)),
            ("body", s("still here")),
            ("priority", Value::U8(2)),
        ]);
        assert_eq!(n.summary, "");
        assert_eq!(n.body, Markup::plain("still here"));
        assert!(matches!(urgency_of(&n), Urgency::NORMAL));
    }

    #[test]
    fn priorities_map_to_urgencies() {
        for (priority, expected) in [
            ("low", Urgency::LOW),
            ("normal", Urgency::NORMAL),
            ("high", Urgency::NORMAL),
            ("urgent", Urgency::CRITICAL),
            ("bogus", Urgency::NORMAL),
        ] {
            let n = parse(&[("priority", s(priority))]);
            assert_eq!(
                std::mem::discriminant(&urgency_of(&n)),
                std::mem::discriminant(&expected),
                "{priority}"
            );
        }
    }

    fn button(fields: &[(&str, Value)]) -> Value {
        Value::Dict {
            key: Signature::new("s").unwrap(),
            val: Signature::new("v").unwrap(),
            entries: fields
                .iter()
                .map(|(k, v)| (s(k), Value::Variant(Box::new(v.clone()))))
                .collect(),
        }
    }

    fn buttons(items: Vec<Value>) -> Value {
        Value::Array {
            elem: Signature::new("a{sv}").unwrap(),
            items,
        }
    }

    fn labels(n: &Notification) -> Vec<(String, String)> {
        n.actions
            .iter()
            .map(|(k, l)| (k.to_string(), l.to_string()))
            .collect()
    }

    #[test]
    fn buttons_become_actions_keyed_by_their_index() {
        let (n, actions) = with_buttons(&[(
            "buttons",
            buttons(vec![
                button(&[("label", s("Open")), ("action", s("app.open"))]),
                button(&[
                    ("label", s("Reply")),
                    ("action", s("app.reply")),
                    ("target", s("hi")),
                    ("purpose", s("system.custom-alert")),
                ]),
            ]),
        )]);
        assert_eq!(
            labels(&n),
            [("0".into(), "Open".into()), ("1".into(), "Reply".into())]
        );
        assert_eq!(
            actions,
            [
                PortalAction {
                    action: "app.open".into(),
                    target: None
                },
                PortalAction {
                    action: "app.reply".into(),
                    target: Some(s("hi"))
                },
            ]
        );
    }

    #[test]
    fn buttons_without_a_label_or_action_are_left_out_and_three_are_kept() {
        let ok = |n: &str| button(&[("label", s(n)), ("action", s(&format!("app.{n}")))]);
        let (n, actions) = with_buttons(&[(
            "buttons",
            buttons(vec![
                button(&[("action", s("app.nolabel"))]),
                button(&[("label", s("No action"))]),
                button(&[("label", s("")), ("action", s("app.empty"))]),
                button(&[("label", Value::U32(1)), ("action", s("app.typed"))]),
                ok("a"),
                ok("b"),
                ok("c"),
                ok("d"),
            ]),
        )]);
        let shown: Vec<String> = labels(&n).into_iter().map(|(_, l)| l).collect();
        assert_eq!(shown, ["a", "b", "c"]);
        assert_eq!(actions.len(), 3);
    }

    #[test]
    fn no_buttons_is_no_actions() {
        let (n, actions) = with_buttons(&[("buttons", s("not a list"))]);
        assert!(labels(&n).is_empty());
        assert!(actions.is_empty());
    }

    #[test]
    fn the_default_action_is_kept_for_a_tap() {
        let PostNotification {
            notification: n,
            actions,
            default_action: default,
            ..
        } = parse_all(&[
            ("default-action", s("app.open")),
            (
                "default-action-target",
                Value::Variant(Box::new(s("thread-7"))),
            ),
            (
                "buttons",
                buttons(vec![button(&[
                    ("label", s("Reply")),
                    ("action", s("app.reply")),
                ])]),
            ),
        ]);
        assert_eq!(
            default,
            Some(PortalAction {
                action: "app.open".into(),
                target: Some(s("thread-7")),
            })
        );
        assert_eq!(actions.len(), 1);
        assert!(n.actions.has_default());
        let shown: Vec<&str> = n.actions.buttons().map(|(_, l)| l).collect();
        assert_eq!(shown, ["Reply"]);
    }

    fn reply_button(fields: &[(&str, Value)]) -> Value {
        let mut fields = fields.to_vec();
        fields.push(("purpose", s("im.reply-with-text")));
        button(&fields)
    }

    #[test]
    fn a_reply_with_text_button_opens_a_field() {
        let PostNotification {
            notification: n,
            actions,
            reply,
            ..
        } = parse_all(&[(
            "buttons",
            buttons(vec![
                button(&[("label", s("Open")), ("action", s("app.open"))]),
                reply_button(&[
                    ("label", s("Answer")),
                    ("action", s("app.reply")),
                    ("target", s("thread-7")),
                ]),
                button(&[("label", s("Mute")), ("action", s("app.mute"))]),
            ]),
        )]);
        assert_eq!(
            labels(&n),
            [
                ("0".into(), "Open".into()),
                (INLINE_REPLY.into(), "Answer".into()),
                ("1".into(), "Mute".into()),
            ]
        );
        let names: Vec<&str> = actions.iter().map(|a| a.action.as_str()).collect();
        assert_eq!(names, ["app.open", "app.mute"]);
        assert_eq!(
            reply,
            Some(PortalAction {
                action: "app.reply".into(),
                target: Some(s("thread-7")),
            })
        );
    }

    #[test]
    fn a_reply_button_without_a_label_is_called_reply() {
        let PostNotification {
            notification: n,
            reply,
            ..
        } = parse_all(&[(
            "buttons",
            buttons(vec![reply_button(&[("action", s("reply"))])]),
        )]);
        assert_eq!(labels(&n), [(INLINE_REPLY.into(), "Reply".into())]);
        assert!(reply.is_some());
    }

    #[test]
    fn only_the_first_reply_button_opens_a_field() {
        let PostNotification {
            notification: n,
            actions,
            reply,
            ..
        } = parse_all(&[(
            "buttons",
            buttons(vec![
                reply_button(&[("label", s("Reply")), ("action", s("first"))]),
                reply_button(&[("label", s("Reply all")), ("action", s("second"))]),
            ]),
        )]);
        assert_eq!(
            labels(&n),
            [
                (INLINE_REPLY.into(), "Reply".into()),
                ("0".into(), "Reply all".into()),
            ]
        );
        assert_eq!(reply.unwrap().action, "first");
        assert_eq!(actions[0].action, "second");
    }

    #[test]
    fn a_reply_button_needs_an_action() {
        let PostNotification {
            notification: n,
            reply,
            ..
        } = parse_all(&[(
            "buttons",
            buttons(vec![reply_button(&[("label", s("Reply"))])]),
        )]);
        assert!(labels(&n).is_empty());
        assert_eq!(reply, None);
    }

    #[test]
    fn no_default_action_is_no_tap() {
        for entries in [
            vec![],
            vec![("default-action", s(""))],
            vec![("default-action", Value::U32(1))],
            vec![("default-action-target", s("orphan"))],
        ] {
            let PostNotification {
                notification: n,
                default_action: default,
                ..
            } = parse_all(&entries);
            assert_eq!(default, None);
            assert!(!n.actions.has_default());
        }
    }
}
