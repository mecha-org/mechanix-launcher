use mecha_wayland::mechanix_widgets::prelude::FontBook;
use mecha_wayland::prelude::*;
use screen::Screen;
use services::KeepAwake;

use crate::Notifications;
use crate::action_button::ActionButton;
use crate::actions::NotificationActions;
use crate::card_actions::{CardActions, CardActionsBuilder, ToggleActions};
use crate::card_body::{CardBody, CardExpand, ExpandCard};
use crate::notification_store::NotificationStore;
use crate::notifications::on_store_changed;
use crate::notify::{Notification, Notify, append_notifications};
use crate::notify_signal::notify_signal;
use crate::reply_field::ReplyField;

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

        let mut checked = 0;
        for id in descendants(&app, panel) {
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
            "a drag while replying changes nothing"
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
