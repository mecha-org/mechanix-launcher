//! Posting and withdrawing under a key: a new card, an update in place,
//! a removal, keys from different apps kept apart, and buttons, taps and
//! replies that go back to their app.
//!
//! The fixture has no D-Bus: a D-Bus signal would panic, so a card
//! withdrawn without one proves nothing was announced.

use mecha_wayland::prelude::*;

use super::sources::panel;
use crate::action_button::ActionButton;
use crate::actions::{DEFAULT, INLINE_REPLY, NotificationActions};
use crate::card::Card;
use crate::card_actions::CardActions;
use crate::group::CardGroup;
use crate::markup::Markup;
use crate::notification_store::{NotificationStore, PortalAction, Source};
use crate::notify::Notification;
use crate::notify_signal::NotificationSignal;
use crate::post::{
    PortalActionInvoked, PostNotification, WithdrawNotification, on_post, on_withdraw,
};
use crate::reply_field::ReplyField;

/// The actions raised for apps, in order.
#[derive(Default)]
struct Invoked(Vec<PortalActionInvoked>);
impl Resource for Invoked {}

fn app() -> App {
    let mut app = panel();
    app.init_resource::<Invoked>()
        .system(on_post)
        .system(on_withdraw)
        .system(|app: &mut App, e: &PortalActionInvoked| {
            app.resource_mut::<Invoked>().0.push(e.clone());
        });
    app
}

fn post(app: &mut App, app_id: &str, id: &str, body: &str) {
    post_with(app, app_id, id, body, Vec::new());
}

/// Posts with a button labelled after each action.
fn post_with(app: &mut App, app_id: &str, id: &str, body: &str, actions: Vec<PortalAction>) {
    post_full(app, app_id, id, body, actions, None);
}

/// Posts with a button labelled after each action, and `default_action`
/// for a tap.
fn post_full(
    app: &mut App,
    app_id: &str,
    id: &str,
    body: &str,
    actions: Vec<PortalAction>,
    default_action: Option<PortalAction>,
) {
    let mut buttons: Vec<(String, String)> = (0..actions.len())
        .map(|i| (i.to_string(), format!("button {i}")))
        .collect();
    if default_action.is_some() {
        buttons.push((DEFAULT.into(), String::new()));
    }
    app.signal(PostNotification {
        app_id: app_id.into(),
        id: id.into(),
        notification: Notification {
            app_name: app_id.into(),
            summary: id.into(),
            body: Markup::plain(body),
            actions: NotificationActions::from_pairs(buttons),
            ..Default::default()
        },
        actions,
        default_action,
        reply: None,
    });
    settle(app);
}

fn action(name: &str, target: Option<Value>) -> PortalAction {
    PortalAction {
        action: name.into(),
        target,
    }
}

fn press(app: &mut App, id: u32, key: &str) {
    app.signal(NotificationSignal::InvokeAction(id, key.into()));
    settle(app);
}

fn invoked(app: &mut App) -> Vec<PortalActionInvoked> {
    std::mem::take(&mut app.resource_mut::<Invoked>().0)
}

fn withdraw(app: &mut App, app_id: &str, id: &str) {
    app.signal(WithdrawNotification {
        app_id: app_id.into(),
        id: id.into(),
    });
    settle(app);
}

fn settle(app: &mut App) {
    app.tick();
    app.tick();
}

/// The cards' notification IDs, in no order.
fn cards(app: &mut App) -> Vec<u32> {
    let mut ids: Vec<u32> = app
        .widgets::<Card>()
        .map(|(_, card)| card.notification_id)
        .collect();
    ids.sort_unstable();
    ids
}

fn shown(app: &App, app_id: &str, id: &str) -> Option<u32> {
    app.resource::<NotificationStore>().find_portal(app_id, id)
}

fn body(app: &App, id: u32) -> Markup {
    let store = app.resource::<NotificationStore>();
    store.get(id).unwrap().notification.body.clone()
}

#[test]
fn posting_shows_a_card_under_the_key() {
    let mut app = app();
    post(&mut app, "org.example.Chat", "msg-1", "hello");

    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();
    assert_eq!(cards(&mut app), [id]);
    let store = app.resource::<NotificationStore>();
    assert_eq!(
        store.get(id).unwrap().source,
        Source::Portal {
            app_id: "org.example.Chat".into(),
            id: "msg-1".into(),
            actions: Vec::new(),
            default_action: None,
            reply: None,
        }
    );
}

#[test]
fn posting_the_same_key_again_updates_that_card() {
    let mut app = app();
    post(&mut app, "org.example.Chat", "msg-1", "hello");
    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();

    post(&mut app, "org.example.Chat", "msg-1", "hello again");

    assert_eq!(shown(&app, "org.example.Chat", "msg-1"), Some(id));
    assert_eq!(cards(&mut app), [id]);
    assert_eq!(body(&app, id), Markup::plain("hello again"));
}

#[test]
fn withdrawing_removes_the_card_without_a_signal() {
    let mut app = app();
    post(&mut app, "org.example.Chat", "msg-1", "hello");
    post(&mut app, "org.example.Chat", "msg-2", "there");
    let kept = shown(&app, "org.example.Chat", "msg-2").unwrap();

    withdraw(&mut app, "org.example.Chat", "msg-1");

    assert_eq!(shown(&app, "org.example.Chat", "msg-1"), None);
    assert_eq!(cards(&mut app), [kept]);
}

#[test]
fn withdrawing_an_unknown_key_changes_nothing() {
    let mut app = app();
    post(&mut app, "org.example.Chat", "msg-1", "hello");
    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();

    withdraw(&mut app, "org.example.Chat", "msg-9");
    withdraw(&mut app, "org.example.Mail", "msg-1");

    assert_eq!(cards(&mut app), [id]);
}

#[test]
fn the_same_id_from_two_apps_is_two_cards() {
    let mut app = app();
    post(&mut app, "org.example.Chat", "1", "chat");
    post(&mut app, "org.example.Mail", "1", "mail");
    let chat = shown(&app, "org.example.Chat", "1").unwrap();
    let mail = shown(&app, "org.example.Mail", "1").unwrap();
    assert_ne!(chat, mail);
    assert_eq!(cards(&mut app), [chat.min(mail), chat.max(mail)]);

    withdraw(&mut app, "org.example.Chat", "1");

    assert_eq!(cards(&mut app), [mail]);
    assert_eq!(body(&app, mail), Markup::plain("mail"));
}

#[test]
fn pressing_a_button_asks_its_app_and_removes_the_card() {
    let mut app = app();
    let reply = Some(Value::Str("hi".into()));
    post_with(
        &mut app,
        "org.example.Chat",
        "msg-1",
        "hello",
        vec![action("app.open", None), action("app.reply", reply.clone())],
    );
    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();

    press(&mut app, id, "1");

    assert_eq!(
        invoked(&mut app),
        [PortalActionInvoked {
            app_id: "org.example.Chat".into(),
            id: "msg-1".into(),
            action: "app.reply".into(),
            target: reply,
            activation_token: None,
            response: None,
        }]
    );
    assert_eq!(cards(&mut app), []);
}

#[test]
fn an_update_replaces_the_buttons() {
    let mut app = app();
    post_with(
        &mut app,
        "org.example.Chat",
        "msg-1",
        "a",
        vec![action("app.old", None)],
    );
    post_with(
        &mut app,
        "org.example.Chat",
        "msg-1",
        "b",
        vec![action("app.new", None)],
    );
    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();

    press(&mut app, id, "0");

    let names: Vec<String> = invoked(&mut app).into_iter().map(|i| i.action).collect();
    assert_eq!(names, ["app.new"]);
}

#[test]
fn a_key_with_no_action_asks_nothing() {
    let mut app = app();
    post_with(
        &mut app,
        "org.example.Chat",
        "msg-1",
        "a",
        vec![action("app.open", None)],
    );
    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();

    press(&mut app, id, "7");
    press(&mut app, id, "default");

    assert_eq!(invoked(&mut app), []);
}

#[test]
fn a_freedesktop_card_is_not_asked_through_the_portal() {
    // Its press goes to `org.freedesktop.Notifications`, which this fixture
    // lacks; what decides the way is tested here.
    assert_eq!(crate::post::invoked(&Source::Freedesktop, "0"), None);
}

/// Taps the card showing notification `id`.
fn tap(app: &mut App, id: u32) {
    let card = app
        .widgets::<Card>()
        .find(|(_, c)| c.notification_id == id)
        .map(|(node, _)| node)
        .unwrap();
    // The card's first child is its content, which takes the tap.
    let content = app.children(card).unwrap()[0];
    let clicked = Clicked {
        contact: Some(ContactId::Mouse),
        position: Point::ZERO,
    };
    app.emit(clicked, content);
    settle(app);
}

fn group_open(app: &mut App) -> bool {
    app.widgets::<CardGroup>().next().unwrap().1.expanded
}

#[test]
fn a_second_tap_on_a_lone_card_invokes_its_default_action() {
    let mut app = app();
    let target = Some(Value::Str("thread-7".into()));
    post_full(
        &mut app,
        "org.example.Chat",
        "msg-1",
        "hello",
        vec![action("app.reply", None)],
        Some(action("app.open", target.clone())),
    );
    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();

    tap(&mut app, id);
    assert_eq!(invoked(&mut app), [], "the first tap only expands it");

    tap(&mut app, id);

    assert_eq!(
        invoked(&mut app),
        [PortalActionInvoked {
            app_id: "org.example.Chat".into(),
            id: "msg-1".into(),
            action: "app.open".into(),
            target,
            activation_token: None,
            response: None,
        }]
    );
    assert_eq!(cards(&mut app), []);
}

#[test]
fn tapping_a_closed_group_opens_it_and_then_invokes() {
    let mut app = app();
    let open = || Some(action("app.open", None));
    post_full(
        &mut app,
        "org.example.Chat",
        "msg-1",
        "a",
        Vec::new(),
        open(),
    );
    post_full(
        &mut app,
        "org.example.Chat",
        "msg-2",
        "b",
        Vec::new(),
        open(),
    );
    let newest = shown(&app, "org.example.Chat", "msg-2").unwrap();

    tap(&mut app, newest);

    assert!(group_open(&mut app));
    assert_eq!(invoked(&mut app), []);
    assert_eq!(cards(&mut app).len(), 2);

    tap(&mut app, newest);

    let ids: Vec<String> = invoked(&mut app).into_iter().map(|i| i.id).collect();
    assert_eq!(ids, ["msg-2"]);
}

#[test]
fn tapping_a_card_without_a_default_action_asks_nothing() {
    let mut app = app();
    post_with(
        &mut app,
        "org.example.Chat",
        "msg-1",
        "a",
        vec![action("app.open", None)],
    );
    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();

    tap(&mut app, id);
    tap(&mut app, id);

    assert_eq!(invoked(&mut app), []);
    assert_eq!(cards(&mut app), [id]);
}

#[test]
fn an_update_can_add_a_default_action() {
    let mut app = app();
    post(&mut app, "org.example.Chat", "msg-1", "a");
    post_full(
        &mut app,
        "org.example.Chat",
        "msg-1",
        "b",
        Vec::new(),
        Some(action("app.open", None)),
    );
    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();

    tap(&mut app, id);
    tap(&mut app, id);

    let names: Vec<String> = invoked(&mut app).into_iter().map(|i| i.action).collect();
    assert_eq!(names, ["app.open"]);
}

#[test]
fn the_default_action_is_not_a_button() {
    let mut app = app();
    post_full(
        &mut app,
        "org.example.Chat",
        "msg-1",
        "a",
        vec![action("app.reply", None)],
        Some(action("app.open", None)),
    );

    let (_, bar) = app.widgets::<CardActions>().next().unwrap();
    assert_eq!(bar.len(), 1);
}

/// Taps `node` as a finger does: `Clicked` goes to it and to each node
/// above it up to its card's content, deepest first.
fn tap_on(app: &mut App, node: NodeId) {
    let (card, _) = app.widgets::<Card>().next().unwrap();
    let content = app.children(card).unwrap()[0];
    let mut hit = vec![node];
    while *hit.last().unwrap() != content {
        let above = app.parent(*hit.last().unwrap()).unwrap();
        hit.push(above);
    }
    let clicked = Clicked {
        contact: Some(ContactId::Mouse),
        position: Point::ZERO,
    };
    app.emit(clicked, hit);
    settle(app);
}

#[test]
fn pressing_a_button_does_not_also_tap_the_card() {
    let mut app = app();
    post_full(
        &mut app,
        "org.example.Chat",
        "msg-1",
        "a",
        vec![action("app.mark-read", None)],
        Some(action("app.open", None)),
    );
    let (button, _) = app.widgets::<ActionButton>().next().unwrap();

    tap_on(&mut app, button);

    let names: Vec<String> = invoked(&mut app).into_iter().map(|i| i.action).collect();
    assert_eq!(names, ["app.mark-read"]);
}

#[test]
fn reply_opens_its_field_without_tapping_the_card() {
    let mut app = app();
    let buttons = vec![
        (INLINE_REPLY.into(), "Reply".into()),
        (DEFAULT.into(), String::new()),
    ];
    app.signal(PostNotification {
        app_id: "org.example.Chat".into(),
        id: "msg-1".into(),
        notification: Notification {
            app_name: "org.example.Chat".into(),
            summary: "msg-1".into(),
            actions: NotificationActions::from_pairs(buttons),
            ..Default::default()
        },
        actions: Vec::new(),
        default_action: Some(action("app.open", None)),
        reply: Some(action("app.reply", None)),
    });
    settle(&mut app);
    let (button, _) = app.widgets::<ActionButton>().next().unwrap();
    let (field, _) = app.widgets::<ReplyField>().next().unwrap();

    tap_on(&mut app, button);

    assert_eq!(invoked(&mut app), []);
    let shown = app.component::<LayoutStyle>(field).unwrap().display != Display::Hidden;
    assert!(shown, "the field opens");

    // The field's first child is its input.
    let input = app.children(field).unwrap()[0];
    tap_on(&mut app, input);

    assert_eq!(invoked(&mut app), []);
}

/// Posts with a reply button for `reply`, and nothing else.
fn post_reply(app: &mut App, id: &str, reply: Option<PortalAction>) {
    let buttons = vec![(INLINE_REPLY.into(), "Reply".into())];
    app.signal(PostNotification {
        app_id: "org.example.Chat".into(),
        id: id.into(),
        notification: Notification {
            app_name: "org.example.Chat".into(),
            summary: id.into(),
            actions: NotificationActions::from_pairs(buttons),
            ..Default::default()
        },
        actions: Vec::new(),
        default_action: None,
        reply,
    });
    settle(app);
}

fn reply(app: &mut App, id: u32, text: &str) {
    app.signal(NotificationSignal::ReplyToNotifications(id, text.into()));
    settle(app);
}

#[test]
fn a_reply_asks_the_reply_action_with_its_text() {
    let mut app = app();
    let target = Some(Value::Str("thread-7".into()));
    post_reply(&mut app, "msg-1", Some(action("app.reply", target.clone())));
    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();

    reply(&mut app, id, "on my way");

    assert_eq!(
        invoked(&mut app),
        [PortalActionInvoked {
            app_id: "org.example.Chat".into(),
            id: "msg-1".into(),
            action: "app.reply".into(),
            target,
            activation_token: None,
            response: Some("on my way".into()),
        }]
    );
    assert_eq!(cards(&mut app), []);
}

#[test]
fn a_reply_without_a_reply_action_asks_nothing() {
    let mut app = app();
    post_reply(&mut app, "msg-1", None);
    let id = shown(&app, "org.example.Chat", "msg-1").unwrap();

    reply(&mut app, id, "hi");

    assert_eq!(invoked(&mut app), []);
    assert_eq!(cards(&mut app), []);
}

#[test]
fn the_reply_key_names_the_reply_action() {
    let source = Source::Portal {
        app_id: "org.example.Chat".into(),
        id: "msg-1".into(),
        actions: Vec::new(),
        default_action: None,
        reply: Some(action("app.reply", None)),
    };
    let invoked = crate::post::invoked(&source, INLINE_REPLY).unwrap();
    assert_eq!(invoked.action, "app.reply");
    assert_eq!(invoked.response, None);
}
