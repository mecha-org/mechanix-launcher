//! The notifications by key: what the focus reaches, and what it does there.

use mecha_wayland::prelude::*;
use screen::Screen;

use super::responsive::{actions, app, notify};
use crate::Notifications;
use crate::card::Card;
use crate::card_body::{CardBody, CardExpand, ExpandCard};
use crate::group::{CardGroup, RemoveCard};
use crate::notification_store::PortalAction;
use crate::notify::{Notification, Notify, append_notifications};
use crate::options_menu::OptionsMenu;
use crate::post::{PortalActionInvoked, PostNotification, on_post};
use crate::reply_field::ReplyField;

struct Fixture {
    app: App,
    window: NodeId,
}

impl Fixture {
    fn new() -> Self {
        let mut app = app();
        let style = LayoutStyle::default().size(px(540.0), px(620.0));
        let window = app.spawn(app.root(), window().layout(style)).id();
        Notifications.build(&mut app, window);
        app.resource_mut::<KeyboardWindow>().0 = Some(window);
        Self { app, window }
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.app.tick();
        }
    }

    fn send(&mut self, intent: NavIntent) {
        self.app.signal(intent);
        self.app.flush();
        self.settle();
    }

    fn go(&mut self, direction: NavDirection) {
        self.send(NavIntent::Move(direction));
    }

    fn focused(&self) -> NodeId {
        let focus = self.app.resource::<NavFocus>();
        focus.focused(self.window).expect("nothing focused")
    }

    /// The widget of this type the focus is in.
    fn focused_in<W: Widget>(&self) -> Option<NodeId> {
        let mut around = self.app.ancestors(self.focused());
        around.find(|&n| self.app.widget::<W>(n).is_some())
    }

    /// Oldest first.
    fn cards(&mut self) -> Vec<NodeId> {
        let mut cards: Vec<_> = self
            .app
            .widgets::<Card>()
            .map(|(id, c)| (c.notification_id, id))
            .collect();
        cards.sort_by_key(|(id, _)| *id);
        cards.into_iter().map(|(_, card)| card).collect()
    }

    /// The focus on the notification itself, in `card`, showing.
    fn focus(&mut self, card: NodeId) {
        let message = self.app.widget::<Card>(card).unwrap().message();
        self.app.signal(FocusItem(message));
        self.settle();
        if !self.app.resource::<NavFocus>().is_visible() {
            self.go(NavDirection::Down);
        }
        assert_eq!(self.focused(), message);
    }

    fn shown(&self, node: NodeId) -> bool {
        self.app.component::<LayoutStyle>(node).unwrap().display != Display::Hidden
    }

    /// Whether the card's swipe buttons are revealed. Closed, they are
    /// clipped to no width.
    fn revealed(&self, options: NodeId) -> bool {
        self.app
            .component::<ComputedLayout>(options)
            .unwrap()
            .rect
            .width()
            > 0.0
    }

    fn menu(&mut self) -> NodeId {
        self.app.widgets::<OptionsMenu>().next().unwrap().0
    }
}

use NavDirection::{Down, Left, Right, Up};

#[test]
fn a_stack_opens_by_key_and_its_cards_go_by_where_they_are() {
    let mut f = Fixture::new();
    for i in 0..3 {
        notify(&mut f.app, "Mail", format!("#{i}"));
    }
    f.settle();
    let cards = f.cards();
    f.focus(cards[2]);
    f.send(NavIntent::Activate);
    let (_, group) = f.app.widgets::<CardGroup>().next().unwrap();
    assert!(group.expanded);
    assert_eq!(f.focused_in::<Card>(), Some(cards[2]));
    f.go(Down);
    assert_eq!(f.focused_in::<Card>(), Some(cards[1]), "newest first");
    f.go(Up);
    f.go(Up);
    assert_eq!(f.focused_in::<Card>(), None, "the group's header");
    f.send(NavIntent::Activate);
    let (_, group) = f.app.widgets::<CardGroup>().next().unwrap();
    assert!(!group.expanded);
    assert_eq!(f.focused_in::<Card>(), Some(cards[2]), "all that is left");
}

#[test]
fn a_removed_card_passes_the_focus_to_a_neighbour() {
    let mut f = Fixture::new();
    for name in ["Mail", "Chat", "Calendar"] {
        notify(&mut f.app, name, name.into());
    }
    f.settle();
    let cards = f.cards();
    f.focus(cards[1]);
    f.go(Left);
    f.go(Right);
    let cards_div = f.app.parent(cards[1]).unwrap();
    let group = f.app.parent(cards_div).unwrap();
    f.app.emit(RemoveCard(cards[1]), group);
    f.settle();
    let now = f.focused_in::<Card>();
    assert!(now == Some(cards[0]) || now == Some(cards[2]), "{now:?}");
}

#[test]
fn left_reveals_the_options_and_right_or_back_hides_them() {
    let mut f = Fixture::new();
    notify(&mut f.app, "Mail", "Hello".into());
    f.settle();
    let card = f.cards()[0];
    let message = f.app.widget::<Card>(card).unwrap().message();
    let options = f.app.widget::<Card>(card).unwrap().options();
    f.focus(card);
    for hide in [NavIntent::Move(Right), NavIntent::Back] {
        f.go(Left);
        let first = f.focused();
        assert!(f.app.ancestors(first).any(|n| n == options));
        f.go(Right);
        assert_ne!(f.focused(), first, "Clear");
        f.go(Left);
        if hide == NavIntent::Move(Right) {
            f.go(Left);
            assert_eq!(f.focused(), message, "still open");
        }
        f.send(hide);
        assert_eq!(f.focused(), message);
        assert!(!f.revealed(options));
        f.go(Right);
        assert_eq!(f.focused(), message, "closed, they can't have the focus");
    }
    f.send(NavIntent::Menu);
    assert!(f.revealed(options), "the Menu key does as Left");
}

#[test]
fn the_options_menu_keeps_the_focus_until_back() {
    let mut f = Fixture::new();
    notify(&mut f.app, "Mail", "Hello".into());
    f.settle();
    let card = f.cards()[0];
    f.focus(card);
    f.go(Left);
    let button = f.focused();
    f.send(NavIntent::Activate);
    let menu = f.menu();
    assert!(f.shown(menu));
    for direction in [Down, Down, Left] {
        f.go(direction);
        assert_eq!(f.focused_in::<OptionsMenu>(), Some(menu));
    }
    f.send(NavIntent::Back);
    assert!(!f.shown(menu));
    assert_eq!(f.focused(), button);
}

#[test]
fn a_reply_is_typed_and_left_by_key() {
    let mut f = Fixture::new();
    let notification = Notification {
        app_name: "Chat".into(),
        summary: "Hello".into(),
        actions: actions(&["inline-reply", "Reply", "read", "Mark as Read"]),
        ..Default::default()
    };
    let notify = Notify {
        replaces_id: None,
        notification,
    };
    append_notifications(&mut f.app, &notify);
    f.settle();
    let card = f.cards()[0];
    f.focus(card);
    f.send(NavIntent::Activate);
    f.go(Down);
    let reply_button = f.focused();
    assert_ne!(reply_button, f.app.widget::<Card>(card).unwrap().message());

    f.send(NavIntent::Activate);
    let field = f.focused();
    assert!(f.app.widget::<Input>(field).is_some());
    assert_eq!(f.app.resource::<KeyboardFocus>().focused(), Some(field));
    let reply = f.focused_in::<ReplyField>().unwrap();
    f.send(NavIntent::Back);
    assert!(f.shown(reply), "first the typing stops");
    f.send(NavIntent::Back);
    assert!(!f.shown(reply));
    assert_eq!(f.focused(), reply_button);

    f.app.emit(ExpandCard(CardExpand::Collapsed), card);
    f.settle();
    assert_eq!(f.focused_in::<Card>(), Some(card), "folded under the focus");
}

/// The actions raised for the app.
#[derive(Default)]
struct Invoked(Vec<String>);
impl Resource for Invoked {}

#[test]
fn enter_does_what_a_tap_does() {
    for opens_app in [true, false] {
        let mut f = Fixture::new();
        f.app.init_resource::<Invoked>().system(on_post).system(
            |app: &mut App, e: &PortalActionInvoked| {
                app.resource_mut::<Invoked>().0.push(e.action.clone());
            },
        );
        let items: &[&str] = if opens_app { &["default", ""] } else { &[] };
        f.app.signal(PostNotification {
            app_id: "org.example.Chat".into(),
            id: "msg".into(),
            notification: Notification {
                app_name: "Chat".into(),
                summary: "Hello".into(),
                actions: actions(items),
                ..Default::default()
            },
            actions: Vec::new(),
            default_action: opens_app.then(|| PortalAction {
                action: "app.open".into(),
                target: None,
            }),
            reply: None,
        });
        f.settle();
        let card = f.cards()[0];
        f.focus(card);
        let expanded = |f: &mut Fixture| {
            let (_, body) = f.app.widgets::<CardBody>().next().unwrap();
            body.is_expanded()
        };
        f.send(NavIntent::Activate);
        assert!(expanded(&mut f), "unfolds first");
        assert!(f.app.resource::<Invoked>().0.is_empty());
        f.send(NavIntent::Activate);
        if opens_app {
            assert_eq!(f.app.resource::<Invoked>().0, ["app.open"]);
        } else {
            assert!(f.app.resource::<Invoked>().0.is_empty());
            assert!(!expanded(&mut f), "folds again");
        }
    }
}
