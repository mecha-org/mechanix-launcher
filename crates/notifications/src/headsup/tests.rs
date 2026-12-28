use std::time::{Duration, Instant};

use mecha_wayland::prelude::*;

use super::banner::{Banner, BannerSignal};
use super::close_button::CloseButton;
use super::headsup_card::HeadsupCard;
use super::headsup_signal::NotificationsOpened;
use super::{HeadsupWindow, SHOW_FOR, backpressure, banner_rect, headsup_signal, install};
use crate::card_hints::CardHints;
use crate::hints::{Hints, Urgency};
use crate::millis::Millis;
use crate::notification_store::{NotificationStore, Source};
use crate::notify::Notification;
use crate::notify_signal::NotificationSignal;
use crate::ongoing_dbus::interface::OngoingKind;
use crate::ongoing_dbus::objects::Objects;
use crate::ongoing_dbus::progress::object::Progress;
use crate::tests::responsive;

fn show(source: Source) -> (App, u32) {
    let mut app = App::new();
    app.add_module(RingModule::default());
    responsive::install(&mut app);
    app.register_component::<Role>();
    app.init_resource::<Objects<Progress>>();
    install(&mut app);
    let window = app.resource::<HeadsupWindow>().window;
    let size = LayoutStyle::default().size(px(540.0), px(620.0));
    *app.component_mut::<LayoutStyle>(window).unwrap() = size;
    let notification = Notification {
        app_name: "Files".into(),
        summary: "Copying".into(),
        ..Default::default()
    };
    let id = app
        .resource_mut::<NotificationStore>()
        .add(notification, source);
    headsup_signal::show(&mut app, id);
    app.tick();
    app.tick();
    (app, id)
}

fn close(app: &mut App) {
    let (button, _) = app.widgets::<CloseButton>().next().unwrap();
    let clicked = Clicked {
        contact: Some(ContactId::Mouse),
        position: Point::ZERO,
    };
    app.emit(clicked, button);
    app.tick();
    app.tick();
}

#[test]
fn closing_a_banner_dismisses_its_notification() {
    let (mut app, id) = show(Source::Freedesktop);
    close(&mut app);
    assert!(*app.resource::<Banner>() == Banner::Closed);
    assert_eq!(app.widgets::<HeadsupCard>().count(), 0);
    assert!(app.resource::<NotificationStore>().get(id).is_none());
}

#[test]
fn closing_an_ongoing_banner_keeps_its_card() {
    let (mut app, id) = show(Source::Ongoing(OngoingKind::Progress));
    close(&mut app);
    assert!(*app.resource::<Banner>() == Banner::Closed);
    assert!(app.resource::<NotificationStore>().get(id).is_some());
}

#[test]
fn the_input_region_covers_the_close_button() {
    let (mut app, _) = show(Source::Freedesktop);
    let banner = banner_rect(&app).unwrap();
    let (button, _) = app.widgets::<CloseButton>().next().unwrap();
    let button = app.component::<ComputedLayout>(button).unwrap().rect;
    assert!(banner.width() > 0.0);
    assert!(button.right() <= banner.right() && button.origin.x >= banner.origin.x);
    assert!(button.origin.y >= banner.origin.y && button.bottom() <= banner.bottom());

    close(&mut app);
    assert!(banner_rect(&app).is_none());
}

fn arrive(app: &mut App, urgency: Urgency) -> u32 {
    let hints = Hints {
        urgency,
        ..Default::default()
    };
    let notification = Notification {
        hints: Some(hints),
        ..Default::default()
    };
    let id = app
        .resource_mut::<NotificationStore>()
        .add(notification, Source::Freedesktop);
    headsup_signal::show(app, id);
    id
}

#[test]
fn a_full_queue_drops_normal_banners_but_not_critical_ones() {
    let (mut app, _) = show(Source::Freedesktop);
    let waiting = [(); 3].map(|_| arrive(&mut app, Urgency::NORMAL));
    arrive(&mut app, Urgency::NORMAL);
    let critical = arrive(&mut app, Urgency::CRITICAL);

    let next = std::iter::from_fn(|| backpressure::next(&mut app));
    let order: Vec<u32> = next.map(|e| e.id).collect();
    assert_eq!(order, [critical, waiting[0], waiting[1], waiting[2]]);
}

fn labels(app: &mut App) -> Vec<Display> {
    let labels: Vec<NodeId> = app.widgets::<CardHints>().map(|(id, _)| id).collect();
    let display = |&id: &NodeId| app.component::<LayoutStyle>(id).unwrap().display;
    labels.iter().map(display).collect()
}

/// Runs `app` in real time until a banner shown before now would have hidden.
fn outlast_a_banner(app: &mut App) {
    let wait = SHOW_FOR + Duration::from_millis(500);
    let until = Instant::now() + wait;
    app.resource_mut::<Ring>().timeout(wait);
    while Instant::now() < until {
        app.tick();
        Ring::turn(app);
    }
    app.tick();
}

fn set_urgency(app: &mut App, id: u32, urgency: Urgency) {
    let hints = Hints {
        urgency,
        ..Default::default()
    };
    let mut store = app.resource_mut::<NotificationStore>();
    store.get_mut(id).unwrap().notification.hints = Some(hints);
    drop(store);
    app.signal(NotificationSignal::UpdateNotification(id));
    app.tick();
}

#[test]
fn a_banner_updated_to_critical_stays() {
    let (mut app, id) = show(Source::Freedesktop);
    set_urgency(&mut app, id, Urgency::CRITICAL);
    assert_eq!(labels(&mut app), [Display::Flex], "one banner, refreshed");

    outlast_a_banner(&mut app);
    assert_eq!(*app.resource::<Banner>(), Banner::Open(id));
}

#[test]
fn a_removed_notification_gives_its_banner_to_the_next_one_only() {
    let (mut app, first) = show(Source::Freedesktop);
    let second = arrive(&mut app, Urgency::CRITICAL);
    arrive(&mut app, Urgency::NORMAL);

    app.signal(NotificationSignal::RemoveNotification(first, 3));
    app.signal(BannerSignal::Closed(first));
    app.tick();
    assert!(*app.resource::<Banner>() == Banner::Open(second));
}

#[test]
fn opening_the_drawer_hides_a_critical_banner() {
    let (mut app, id) = show(Source::Freedesktop);
    set_urgency(&mut app, id, Urgency::CRITICAL);

    headsup_signal::on_notifications_opened(&mut app, &NotificationsOpened);
    app.tick();
    assert!(*app.resource::<Banner>() == Banner::Closed);
    assert_eq!(app.widgets::<HeadsupCard>().count(), 0);
    assert!(app.resource::<NotificationStore>().get(id).is_some());
}

#[test]
fn a_critical_card_ignores_its_expiry() {
    let (mut app, id) = show(Source::Freedesktop);
    let expiry = Some(Millis(1_000));
    let mut store = app.resource_mut::<NotificationStore>();
    store.get_mut(id).unwrap().notification.expire_timeout = expiry;
    drop(store);
    let expires = |app: &App| {
        let store = app.resource::<NotificationStore>();
        store.get(id).unwrap().expires_after()
    };
    assert_eq!(expires(&app), Some(Duration::from_secs(1)));
    set_urgency(&mut app, id, Urgency::CRITICAL);
    assert_eq!(expires(&app), None);
}

#[test]
fn a_critical_banner_opens_once_the_normal_one_hides() {
    let (mut app, _) = show(Source::Freedesktop);
    let critical = arrive(&mut app, Urgency::CRITICAL);
    outlast_a_banner(&mut app);
    assert_eq!(*app.resource::<Banner>(), Banner::Open(critical));
}
