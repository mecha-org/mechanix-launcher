use mecha_wayland::mechanix_widgets::prelude::FontBook;
use mecha_wayland::prelude::*;
use screen::Screen;
use services::KeepAwake;

use crate::Notifications;
use crate::action_button::ActionButton;
use crate::actions::NotificationActions;
use crate::card::Card;
use crate::card_actions::{CardActions, CardActionsBuilder, ToggleActions};
use crate::card_body::{CardBody, CardExpand, ExpandCard};
use crate::card_options::CardOptions;
use crate::group::{CardGroup, ToggleGroup};
use crate::notification_store::NotificationStore;
use crate::notifications::on_store_changed;
use crate::notify::{Notification, Notify, append_notifications};
use crate::notify_signal::notify_signal;
use crate::reply_field::ReplyField;
use crate::rich_text::RichText;

const HEIGHT: f32 = 620.0;
const LONG: &str = "with a summary long enough to overflow the card on any screen width";

pub(super) fn app() -> App {
    let mut app = App::new();
    app.add_module(RingModule::default());
    install(&mut app);
    app
}

/// What the panel needs, on an `app` that has a ring already.
pub(crate) fn install(app: &mut App) {
    app.add_module(LayoutModule)
        .add_module(PaintModule)
        .add_module(WindowModule)
        .add_module(InteractivityModule)
        .add_module(MechanixTheme::dark())
        .add_module(TimerModule);
    let mut atlas = Atlas::new();
    let font = atlas.add_font(assets::fonts::GEIST_MONO).unwrap();
    app.insert_resource(atlas);
    app.insert_resource(FontBook::new(font));
    app.init_resource::<KeepAwake>()
        .init_resource::<NotificationStore>()
        .system(notify_signal)
        .system(on_store_changed);
    crate::ongoing::install(app);
}

fn notify(app: &mut App, app_name: &str, summary: String) {
    let notification = Notification {
        app_name: app_name.into(),
        summary,
        ..Default::default()
    };
    append_notifications(
        app,
        &Notify {
            replaces_id: None,
            notification,
        },
    );
}

fn descendants(app: &App, root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if let Some(children) = app.children(id) {
            stack.extend(children.iter().copied());
        }
        out.push(id);
    }
    out
}

#[test]
fn the_panel_fits_every_width() {
    let mut app = app();
    let size = |width| LayoutStyle::default().size(px(width), px(HEIGHT));
    let window = app.spawn(app.root(), window().layout(size(540.0))).id();
    let panel = Notifications.build(&mut app, window);

    for (i, name) in ["Mail", "Messages", "Mail", "Calendar"]
        .into_iter()
        .enumerate()
    {
        notify(&mut app, name, format!("{name} #{i} {LONG}"));
    }

    for width in [320.0, 540.0, 1280.0] {
        *app.component_mut::<LayoutStyle>(window).unwrap() = size(width);
        app.tick();
        app.tick();
        assert!(
            app.widgets::<crate::card::Card>().next().is_some(),
            "no cards"
        );

        // Clipped past the card's edge until it is swiped.
        let options: Vec<NodeId> = app.widgets::<CardOptions>().map(|(id, _)| id).collect();
        let closed: Vec<NodeId> = options
            .into_iter()
            .flat_map(|id| descendants(&app, id))
            .collect();
        let mut checked = 0;
        for id in descendants(&app, panel) {
            if closed.contains(&id) {
                continue;
            }
            let Some(layout) = app.component::<ComputedLayout>(id) else {
                continue;
            };
            let rect = layout.rect;
            if rect.width() <= 0.0 || rect.height() <= 0.0 {
                continue; // hidden
            }
            assert!(
                rect.origin.x >= -0.5 && rect.origin.x + rect.width() <= width + 0.5,
                "at {width}: {id:?} spans {}..{}",
                rect.origin.x,
                rect.origin.x + rect.width(),
            );
            checked += 1;
        }
        assert!(checked > 20, "only {checked} nodes laid out at {width}");
    }
}

fn actions(items: &[&str]) -> NotificationActions {
    NotificationActions::parse(items.iter().map(|s| s.to_string()).collect())
}

#[test]
fn the_action_bar_fits_every_width() {
    let mut app = app();
    let size = |width| LayoutStyle::default().size(px(width), px(HEIGHT));
    let window = app.spawn(app.root(), window().layout(size(540.0))).id();

    let bar = app
        .spawn(
            window,
            CardActionsBuilder {
                notification_id: 1,
                slot: window,
                // Nothing caps how many actions an app may send, so the bar
                // takes more than fit on one row, one of them far too long.
                actions: actions(&[
                    "inline-reply",
                    "Reply",
                    "mark-read",
                    "Mark as Read",
                    "snooze",
                    "Snooze",
                    "mute",
                    "Mute this thread",
                    "archive",
                    "Archive this whole conversation and mute it for a week",
                ]),
            },
        )
        .id();
    app.emit(ToggleActions(true), bar);

    for width in [320.0, 540.0, 1280.0] {
        *app.component_mut::<LayoutStyle>(window).unwrap() = size(width);
        app.tick();
        app.tick();

        let mut checked = 0;
        for id in descendants(&app, bar) {
            let Some(layout) = app.component::<ComputedLayout>(id) else {
                continue;
            };
            let rect = layout.rect;
            if rect.width() <= 0.0 || rect.height() <= 0.0 {
                continue;
            }
            assert!(
                rect.origin.x >= -0.5 && rect.origin.x + rect.width() <= width + 0.5,
                "at {width}: {id:?} spans {}..{}",
                rect.origin.x,
                rect.origin.x + rect.width(),
            );
            checked += 1;
        }
        assert!(checked > 0, "nothing laid out at {width}");
    }
}

#[test]
fn reply_opens_in_place_of_the_buttons() {
    let mut app = app();
    let window = app
        .spawn(
            app.root(),
            window().layout(LayoutStyle::default().size(px(540.0), px(HEIGHT))),
        )
        .id();
    Notifications.build(&mut app, window);
    let notification = Notification {
        app_name: "Chat".into(),
        summary: "Aarav Kumar".into(),
        actions: actions(&["inline-reply", "Reply", "mark-read", "Mark as Read"]),
        ..Default::default()
    };
    append_notifications(
        &mut app,
        &Notify {
            replaces_id: None,
            notification,
        },
    );
    app.tick();
    app.tick();

    let (body, _) = app.widgets::<CardBody>().next().expect("no card body");
    let (bar, _) = app.widgets::<CardActions>().next().expect("no action bar");
    let (reply, _) = app.widgets::<ReplyField>().next().expect("no reply field");
    let reply_button = app
        .widgets::<ActionButton>()
        .find(|(_, b)| b.child.is_some())
        .expect("no reply button")
        .0;
    // The field's second child is the Send/Cancel row.
    let row = app.children(reply).unwrap()[1];
    let cancel = app.children(row).unwrap()[1];
    let hidden =
        |app: &App, n: NodeId| app.component::<LayoutStyle>(n).unwrap().display == Display::Hidden;
    assert!(hidden(&app, bar), "buttons wait for expand");

    app.emit(ExpandCard(CardExpand::Expanded), body);
    app.tick();
    assert!(
        !hidden(&app, bar) && hidden(&app, reply),
        "expanded: buttons"
    );

    // In order along the bar: Reply, then Mark as Read.
    let filled: Vec<bool> = app
        .children(bar)
        .unwrap()
        .iter()
        .flat_map(|&action| descendants(&app, action))
        .filter_map(|id| app.widget::<Button>(id))
        .map(|b| b.props.background.a > 0.0)
        .collect();
    assert_eq!(filled, [true, false], "only the main action is filled");

    click(&mut app, reply_button);
    app.tick();
    assert!(
        hidden(&app, bar) && !hidden(&app, reply),
        "reply: the field"
    );

    for expand in [CardExpand::Expanded, CardExpand::Collapsed] {
        app.emit(ExpandCard(expand), body);
        app.tick();
        assert!(
            hidden(&app, bar) && !hidden(&app, reply),
            "expanding while replying changes nothing"
        );
    }

    let (input, _) = app.widgets::<Input>().next().expect("no input");
    let send = app.children(row).unwrap()[0];
    let size = |app: &App, n: NodeId| app.component::<ComputedLayout>(n).unwrap().rect.size;
    let send_face = app.children(send).unwrap()[0];
    app.tick();
    assert_eq!(size(&app, input).height, 55.0, "field");
    assert_eq!(size(&app, send).height, 48.0, "touch area");
    assert_eq!(size(&app, send_face).height, 28.0, "button");

    let send_off = |app: &App| app.widget::<Button>(send_face).unwrap().props.is_disabled();
    let typed = |app: &App| app.widget::<Input>(input).unwrap().text().to_string();
    let hint = *app.children(input).unwrap().last().unwrap();
    assert!(send_off(&app) && !hidden(&app, hint), "empty");

    let commit = |text: &str| InputEdit {
        commit: Some(text.into()),
        ..Default::default()
    };
    app.emit(commit("  "), input);
    app.tick();
    assert!(send_off(&app) && hidden(&app, hint), "only spaces");

    app.emit(commit("ok"), input);
    app.tick();
    assert!(!send_off(&app), "text enables send");

    click(&mut app, cancel);
    app.tick();
    assert_eq!(typed(&app), "", "cancel drops the draft");
    assert!(send_off(&app), "and send is off again");
    assert!(
        !hidden(&app, bar) && hidden(&app, reply),
        "cancel: buttons again"
    );

    app.emit(ExpandCard(CardExpand::Collapsed), body);
    app.tick();
    assert!(hidden(&app, bar), "drags work again after cancel");
}

#[test]
fn an_opened_group_matches_figma() {
    let mut app = app();
    let window = app
        .spawn(
            app.root(),
            window().layout(LayoutStyle::default().size(px(393.0), px(HEIGHT))),
        )
        .id();
    Notifications.build(&mut app, window);
    notify(&mut app, "Messages", "first".into());
    notify(&mut app, "Messages", "second".into());
    app.tick();
    app.tick();
    let (group, _) = app.widgets::<CardGroup>().next().expect("no group");
    let lines = |app: &mut App| -> Vec<Paint> {
        let cards: Vec<NodeId> = app.widgets::<Card>().map(|(id, _)| id).collect();
        cards
            .iter()
            .map(|&card| *app.children(card).unwrap().last().unwrap())
            .map(|line| app.component::<Paint>(line).unwrap().clone())
            .collect()
    };
    let dim = Paint::Quad(Quad::new(app.color(ColorRole::OutlineVariant)));
    let bright = Paint::Quad(Quad::new(app.color(ColorRole::Outline)));
    assert_eq!(lines(&mut app), [dim.clone(), dim.clone()], "closed");

    app.emit(ToggleGroup, group);
    app.tick();
    app.tick();
    assert_eq!(lines(&mut app), [bright.clone(), bright.clone()], "open");

    notify(&mut app, "Messages", "third".into());
    app.tick();
    app.tick();
    assert!(
        lines(&mut app).iter().all(|l| *l == bright),
        "added while open"
    );

    let rect = |app: &App, n: NodeId| app.component::<ComputedLayout>(n).unwrap().rect;
    let header = app.children(group).unwrap()[0];
    let parts = app.children(header).unwrap().to_vec();
    assert_eq!(rect(&app, header).height(), 64.0);
    assert_eq!(rect(&app, parts[0]).x(), 24.0, "label");
    let chevron = app.children(parts[2]).unwrap()[0];
    assert_eq!(rect(&app, chevron).x(), 349.0);
    assert_eq!(rect(&app, chevron).right(), 369.0);

    let cards: Vec<NodeId> = app.widgets::<Card>().map(|(id, _)| id).collect();
    assert_eq!(cards.len(), 3);
    for card in cards {
        let card_rect = rect(&app, card);
        let line = rect(&app, *app.children(card).unwrap().last().unwrap());
        assert_eq!((line.x(), line.width(), line.height()), (0.0, 393.0, 1.0));
        assert_eq!(line.bottom(), card_rect.bottom(), "under the card");
    }

    app.emit(ToggleGroup, group);
    app.tick();
    assert!(lines(&mut app).iter().all(|l| *l == dim), "closed again");
}

#[test]
fn message_text_is_brighter_in_an_open_group() {
    let mut app = app();
    let window = app
        .spawn(
            app.root(),
            window().layout(LayoutStyle::default().size(px(393.0), px(HEIGHT))),
        )
        .id();
    Notifications.build(&mut app, window);
    for body in ["first", "second"] {
        let notification = Notification {
            app_name: "Messages".into(),
            summary: "Aarav Kumar".into(),
            body: crate::markup::Markup::plain(body.into()),
            ..Default::default()
        };
        append_notifications(
            &mut app,
            &Notify {
                replaces_id: None,
                notification,
            },
        );
    }
    app.tick();
    app.tick();

    let colors = |app: &mut App| -> Vec<Color> {
        let texts: Vec<NodeId> = app.widgets::<RichText>().map(|(id, _)| id).collect();
        texts
            .iter()
            .flat_map(|&id| descendants(app, id))
            .filter_map(|id| app.widget::<Text>(id))
            .map(|text| text.props.color)
            .collect()
    };
    let grey = app.color(ColorRole::OnSecondaryFixedVariant);
    let white = app.color(ColorRole::OnSurface);
    assert_eq!(colors(&mut app), [grey, grey], "closed");

    let (group, _) = app.widgets::<CardGroup>().next().expect("no group");
    app.emit(ToggleGroup, group);
    app.tick();
    assert_eq!(colors(&mut app), [white, white], "open");

    app.emit(ToggleGroup, group);
    app.tick();
    assert_eq!(colors(&mut app), [grey, grey], "closed again");
}

fn click(app: &mut App, node: NodeId) {
    let clicked = Clicked {
        contact: ContactId::Mouse,
        position: Point::ZERO,
    };
    app.emit(clicked, node);
}

#[test]
fn every_action_the_app_sent_gets_a_button() {
    let mut app = app();
    let window = app
        .spawn(
            app.root(),
            window().layout(LayoutStyle::default().size(px(540.0), px(HEIGHT))),
        )
        .id();
    app.spawn(
        window,
        CardActionsBuilder {
            notification_id: 1,
            slot: window,
            actions: actions(&["inline-reply", "Reply", "mark-read", "Mark as Read"]),
        },
    );
    app.tick();

    let (_, bar) = app.widgets::<CardActions>().next().expect("no action bar");
    assert_eq!(bar.len(), 2, "reply is a button like any other action");
}

#[test]
fn a_swiped_card_narrows_beside_its_buttons() {
    for width in [300.0, 393.0, 540.0] {
        let mut app = app();
        app.add_module(AnimationModule).add_module(ScrollModule);
        let size = LayoutStyle::default().size(px(width), px(HEIGHT));
        let window = app.spawn(app.root(), window().layout(size)).id();
        Notifications.build(&mut app, window);
        notify(&mut app, "Mail", "a message that is too long to fit".into());
        app.tick();
        app.tick();
        let (card, _) = app.widgets::<Card>().next().expect("no card");
        let rect = |app: &App, n: NodeId| app.component::<ComputedLayout>(n).unwrap().rect;

        let middle = rect(&app, card).y() + rect(&app, card).height() / 2.0;
        let touch = |app: &mut App, phase: ContactPhase, x: f32| {
            app.signal(ContactInput {
                window,
                contact: ContactId::Touch(0),
                phase,
                position: Point::new(x, middle),
                time: 0,
            });
        };
        touch(&mut app, ContactPhase::Moved, 280.0);
        touch(&mut app, ContactPhase::Pressed, 280.0);
        touch(&mut app, ContactPhase::Moved, 250.0);
        touch(&mut app, ContactPhase::Moved, 20.0);
        touch(&mut app, ContactPhase::Released, 20.0);
        app.tick();
        app.tick();

        let parts = app.children(card).unwrap().to_vec();
        let buttons = app.children(parts[1]).unwrap().to_vec();
        let content = rect(&app, parts[0]);
        let (options, clear) = (rect(&app, buttons[0]), rect(&app, buttons[1]));
        assert_eq!((content.x(), content.right()), (0.0, width - 100.0));
        assert_eq!((options.x(), options.width()), (width - 98.0, 48.0));
        assert_eq!((clear.x(), clear.right()), (width - 48.0, width));
        assert_eq!(options.height(), rect(&app, card).height());
        let surface = Paint::Quad(Quad::new(app.color(ColorRole::Surface)));
        assert_eq!(*app.component::<Paint>(parts[0]).unwrap(), surface);
    }
}

/// A panel `HEIGHT` tall with one card per app in `apps`.
fn panel_of(apps: &[&str]) -> (App, NodeId) {
    let mut app = app();
    app.add_module(AnimationModule).add_module(ScrollModule);
    let size = LayoutStyle::default().size(px(393.0), px(HEIGHT));
    let window = app.spawn(app.root(), window().layout(size)).id();
    Notifications.build(&mut app, window);
    for name in apps {
        notify(&mut app, name, "a title".into());
    }
    app.tick();
    app.tick();
    (app, window)
}

/// Presses at `path[0]`, moves through the rest and lifts.
fn drag(app: &mut App, window: NodeId, path: &[Point]) {
    let mut send = |phase, position, time| {
        app.signal(ContactInput {
            window,
            contact: ContactId::Touch(0),
            phase,
            position,
            time,
        });
        app.flush();
    };
    send(ContactPhase::Moved, path[0], 0);
    send(ContactPhase::Pressed, path[0], 0);
    for (i, &at) in path.iter().enumerate().skip(1) {
        send(ContactPhase::Moved, at, i as u32 * 8);
    }
    let end = path.len() - 1;
    send(ContactPhase::Released, path[end], end as u32 * 8);
    app.tick();
}

fn expanded(app: &mut App) -> Vec<bool> {
    let bars: Vec<NodeId> = app.widgets::<CardActions>().map(|(id, _)| id).collect();
    bars.iter()
        .map(|&bar| app.component::<LayoutStyle>(bar).unwrap().display == Display::Flex)
        .collect()
}

fn middle(app: &App, node: NodeId) -> Point {
    let rect = app.component::<ComputedLayout>(node).unwrap().rect;
    Point::new(
        rect.x() + rect.width() / 2.0,
        rect.y() + rect.height() / 2.0,
    )
}

#[test]
fn a_vertical_drag_on_a_card_scrolls_and_never_expands() {
    let names: Vec<String> = (0..20).map(|i| format!("App {i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (mut app, window) = panel_of(&names);
    let (list, _) = app.widgets::<Scrollable>().next().expect("no list");
    let (card, _) = app.widgets::<Card>().nth(2).expect("no card");
    let from = middle(&app, card);
    let scrolled = |app: &App| app.component::<Viewport>(list).unwrap().scroll.y;

    // One jump past both the card's and the list's slop.
    let up = [
        from,
        Point::new(from.x, from.y - 60.0),
        Point::new(from.x, from.y - 100.0),
    ];
    drag(&mut app, window, &up);
    assert!(scrolled(&app) > 0.0, "scrolled {}", scrolled(&app));

    let down = [
        from,
        Point::new(from.x, from.y + 60.0),
        Point::new(from.x, from.y + 100.0),
    ];
    drag(&mut app, window, &down);
    assert!(expanded(&mut app).iter().all(|e| !e));
}

#[test]
fn a_tap_expands_a_card_and_the_next_one_collapses_it() {
    let (mut app, window) = panel_of(&["Mail"]);
    let (card, _) = app.widgets::<Card>().next().expect("no card");
    let at = middle(&app, card);
    drag(&mut app, window, &[at]);
    assert_eq!(expanded(&mut app), [true]);
    drag(&mut app, window, &[at]);
    assert_eq!(expanded(&mut app), [false], "it has no app to open");
}

#[test]
fn a_tapped_stack_opens_with_only_its_newest_card_expanded() {
    let (mut app, window) = panel_of(&["Mail", "Mail", "Mail"]);
    let cards: Vec<NodeId> = app.widgets::<Card>().map(|(id, _)| id).collect();
    let newest = *cards
        .iter()
        .find(|&&c| app.component::<LayoutStyle>(c).unwrap().display != Display::Hidden)
        .expect("no card shown");
    let at = middle(&app, newest);
    drag(&mut app, window, &[at]);
    let open = expanded(&mut app);
    assert_eq!(open.iter().filter(|e| **e).count(), 1, "{open:?}");
    let bars: Vec<NodeId> = app.widgets::<CardActions>().map(|(id, _)| id).collect();
    let bar = bars[open.iter().position(|e| *e).unwrap()];
    assert!(descendants(&app, newest).contains(&bar), "the newest one");

    let (group, _) = app.widgets::<CardGroup>().next().expect("no group");
    app.emit(ToggleGroup, group);
    app.tick();
    assert_eq!(expanded(&mut app), [false; 3], "closed again");
}
