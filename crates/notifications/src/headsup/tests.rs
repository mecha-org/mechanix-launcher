use mecha_wayland::prelude::*;

use super::close_button::CloseButton;
use super::headsup_card::HeadsupCard;
use super::{Banner, HeadsupWindow, banner_rect, headsup_signal, install};
use crate::notification_store::{NotificationStore, Source};
use crate::notify::Notification;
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
    assert!(*app.resource::<Banner>() == Banner::Hidden);
    assert_eq!(app.widgets::<HeadsupCard>().count(), 0);
    assert!(app.resource::<NotificationStore>().get(id).is_none());
}

#[test]
fn closing_an_ongoing_banner_keeps_its_card() {
    let (mut app, id) = show(Source::Ongoing(OngoingKind::Progress));
    close(&mut app);
    assert!(*app.resource::<Banner>() == Banner::Hidden);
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
