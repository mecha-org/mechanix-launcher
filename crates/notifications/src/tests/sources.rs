//! A portal card goes without any D-Bus signal: no `NotificationClosed`
//! when it is closed, no `ActionInvoked` or `NotificationReplied` when it
//! is acted on.
//!
//! The fixture has no D-Bus: emitting a signal would panic, so a portal
//! card removed without one proves nothing was emitted.

use mecha_wayland::mechanix_widgets::prelude::BottomSheet;
use mecha_wayland::prelude::*;
use screen::Screen;

use super::responsive::app;
use crate::Notifications;
use crate::card::Card;
use crate::dbus_spec::NOTIFIFICATION_DISMISSED;
use crate::notification_store::{NotificationStore, Source};
use crate::notify::Notification;
use crate::notify_signal::NotificationSignal;
use crate::options_menu::OptionsMenu;

/// A panel in a window.
pub(super) fn panel() -> App {
    let mut app = app();
    show_panel(&mut app);
    app
}

/// The panel, in a new window of `app`.
pub(crate) fn show_panel(app: &mut App) {
    let window = app
        .spawn(
            app.root(),
            window().layout(LayoutStyle::default().size(px(540.0), px(620.0))),
        )
        .id();
    Notifications.build(app, window);
}

/// Adds a portal notification from `app_id` and shows its card.
fn post(app: &mut App, app_id: &str, id: &str) -> u32 {
    let notification = Notification {
        app_name: app_id.into(),
        summary: id.into(),
        ..Default::default()
    };
    let source = Source::Portal {
        app_id: app_id.into(),
        id: id.into(),
        actions: Vec::new(),
        default_action: None,
        reply: None,
    };
    let id = app
        .resource_mut::<NotificationStore>()
        .add(notification, source);
    app.signal(NotificationSignal::AddNotification(id, app_id.into()));
    app.tick();
    id
}

/// Sends `signal`, and lets it and what it raises run.
fn send(app: &mut App, signal: NotificationSignal) {
    app.signal(signal);
    app.tick();
    app.tick();
}

fn cards(app: &mut App) -> usize {
    app.widgets::<Card>().count()
}

fn stored(app: &App) -> usize {
    app.resource::<NotificationStore>()
        .entries
        .values()
        .map(Vec::len)
        .sum()
}

#[test]
fn a_dismissed_portal_card_goes_without_a_signal() {
    let mut app = panel();
    let id = post(&mut app, "org.example.Chat", "msg-1");
    post(&mut app, "org.example.Chat", "msg-2");
    assert_eq!(cards(&mut app), 2);

    send(
        &mut app,
        NotificationSignal::RemoveNotification(id, NOTIFIFICATION_DISMISSED),
    );

    assert_eq!(cards(&mut app), 1);
    assert_eq!(stored(&app), 1);
}

#[test]
fn clearing_a_portal_group_goes_without_a_signal() {
    let mut app = panel();
    post(&mut app, "org.example.Chat", "msg-1");
    post(&mut app, "org.example.Chat", "msg-2");
    post(&mut app, "org.example.Mail", "inbox");

    send(
        &mut app,
        NotificationSignal::CloseGroupNotifications("org.example.Chat".into()),
    );

    assert_eq!(cards(&mut app), 1);
    assert_eq!(stored(&app), 1);
}

#[test]
fn clearing_all_portal_cards_goes_without_a_signal() {
    let mut app = panel();
    post(&mut app, "org.example.Chat", "msg-1");
    post(&mut app, "org.example.Mail", "inbox");

    send(&mut app, NotificationSignal::CloseAllNotifications);

    assert_eq!(cards(&mut app), 0);
    assert_eq!(stored(&app), 0);
}

#[test]
fn acting_on_a_portal_card_goes_without_a_signal() {
    let mut app = panel();
    let action = post(&mut app, "org.example.Chat", "msg-1");
    let reply = post(&mut app, "org.example.Chat", "msg-2");

    send(
        &mut app,
        NotificationSignal::InvokeAction(action, "open".into()),
    );
    send(
        &mut app,
        NotificationSignal::ReplyToNotifications(reply, "hi".into()),
    );

    assert_eq!(cards(&mut app), 0);
    assert_eq!(stored(&app), 0);
}

#[test]
fn the_options_sheet_opens_at_the_bottom_and_closes() {
    let mut app = panel();
    let id = post(&mut app, "org.example.Chat", "a");
    let (menu, _) = app.widgets::<OptionsMenu>().next().unwrap();
    let (sheet, surface, body) = {
        let (id, sheet) = app.widgets::<BottomSheet>().next().unwrap();
        (id, sheet.surface(), sheet.body())
    };
    let hidden = |app: &App| {
        let style = app.component::<LayoutStyle>(menu).unwrap();
        style.display == Display::Hidden
    };
    assert!(hidden(&app), "closed at first");

    send(&mut app, NotificationSignal::ShowOptions(id));
    assert!(!hidden(&app), "options open it");
    let rect = app.component::<ComputedLayout>(surface).unwrap().rect;
    assert_eq!((rect.x(), rect.width()), (0.0, 540.0), "full width");
    assert_eq!(rect.bottom(), 620.0, "at the bottom");

    let outside = Clicked {
        contact: Some(ContactId::Mouse),
        position: Point::new(10.0, 20.0),
    };
    app.emit(outside, sheet);
    app.tick();
    app.tick();
    assert!(hidden(&app), "tapping outside closes it");

    send(&mut app, NotificationSignal::ShowOptions(id));
    let list = app.children(body).unwrap()[0];
    let row = app.children(list).unwrap()[0];
    let clicked = Clicked {
        contact: Some(ContactId::Mouse),
        position: Point::ZERO,
    };
    app.emit(clicked, row);
    app.tick();
    app.tick();
    assert!(hidden(&app), "picking a row closes it");
    let (card, _) = app.widgets::<Card>().next().unwrap();
    let style = app.component::<LayoutStyle>(card).unwrap();
    assert_eq!(style.display, Display::Hidden, "the card is snoozed");
}

#[test]
fn the_options_sheet_scrolls_when_its_rows_do_not_fit() {
    let mut app = app();
    app.add_module(AnimationModule).add_module(ScrollModule);
    let size = LayoutStyle::default().size(px(540.0), px(160.0));
    let window = app.spawn(app.root(), window().layout(size)).id();
    Notifications.build(&mut app, window);
    let id = post(&mut app, "org.example.Chat", "a");
    send(&mut app, NotificationSignal::ShowOptions(id));

    let (_, sheet) = app.widgets::<BottomSheet>().next().unwrap();
    let body = sheet.body();
    let list = app.children(body).unwrap()[0];
    let mut touch = |phase, y, time| {
        app.signal(ContactInput {
            window,
            contact: ContactId::Touch(0),
            phase,
            position: Point::new(100.0, y),
            time,
        });
        app.flush();
    };
    touch(ContactPhase::Moved, 140.0, 0);
    touch(ContactPhase::Pressed, 140.0, 0);
    touch(ContactPhase::Moved, 120.0, 8);
    touch(ContactPhase::Moved, 90.0, 16);

    let scroll = app.component::<Viewport>(list).unwrap().scroll;
    assert!(scroll.y > 0.0, "scrolled {scroll:?}");
}

/// A connection banner shows its state in its glyph, as the drawer's
/// Bluetooth cards show theirs.
#[test]
fn connection_banners_carry_their_state_glyph() {
    use crate::headsup::headsup_signal::{on_bluetooth_connection, on_wifi_connection};
    use crate::image::Image;
    use assets::icons::{bluetooth, wifi};
    use services::{
        BluetoothConnectionChanged, DeviceConnection, WifiConnection, WifiConnectionChanged,
    };

    let mut app = panel();
    app.system(on_bluetooth_connection)
        .system(on_wifi_connection);
    // Each banner's SVG, newest last.
    let glyphs = |app: &App| -> Vec<(String, Vec<u8>)> {
        let mut entries: Vec<_> = app
            .resource::<NotificationStore>()
            .entries
            .values()
            .flatten()
            .map(|e| (e.id, e.notification.clone()))
            .collect();
        entries.sort_by_key(|(id, _)| *id);
        entries
            .into_iter()
            .filter_map(|(_, n)| match n.image {
                Some(Image::Glyph(svg)) => Some((n.summary, svg.to_vec())),
                _ => None,
            })
            .collect()
    };
    let gaia = || Some("gaia".to_owned());
    app.signal(BluetoothConnectionChanged(DeviceConnection::Connected(
        gaia(),
    )));
    app.signal(BluetoothConnectionChanged(DeviceConnection::Disconnected(
        gaia(),
    )));
    app.signal(WifiConnectionChanged(WifiConnection::Disconnected(Some(
        "home".into(),
    ))));
    app.tick();
    assert_eq!(
        glyphs(&app),
        [
            ("gaia".to_owned(), bluetooth::CONNECTED.to_vec()),
            ("gaia".to_owned(), bluetooth::SLASH.to_vec()),
            ("home".to_owned(), wifi::SLASH.to_vec()),
        ]
    );
}
