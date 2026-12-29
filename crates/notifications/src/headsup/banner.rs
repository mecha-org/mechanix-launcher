use mecha_wayland::prelude::*;

use super::{backpressure, clear, draw, hide_window};
use crate::notification_store::NotificationStore;
use crate::notify_signal::NotificationSignal;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Banner {
    #[default]
    Closed,
    Open(u32),
}
impl Resource for Banner {}

pub enum BannerSignal {
    Arrived,
    Updated(u32),
    Closed(u32),
}
impl Signal for BannerSignal {}

pub fn install(app: &mut App) {
    app.init_resource::<Banner>();
    app.system(on_banner_signal).system(on_store_changed);
}

fn on_banner_signal(app: &mut App, e: &BannerSignal) {
    let banner = *app.resource::<Banner>();
    match (banner, e) {
        (Banner::Closed, BannerSignal::Arrived) => open_next(app),
        (Banner::Open(shown), BannerSignal::Closed(id)) if shown == *id => open_next(app),
        (Banner::Open(shown), BannerSignal::Updated(id)) if shown == *id => redraw(app, shown),

        (Banner::Open(_), BannerSignal::Arrived) => {}
        (_, BannerSignal::Closed(_) | BannerSignal::Updated(_)) => {}
    }
}

fn open_next(app: &mut App) {
    let next = backpressure::next(app);
    clear(app);
    let Some(entry) = next else {
        *app.resource_mut::<Banner>() = Banner::Closed;
        hide_window(app);
        return;
    };
    *app.resource_mut::<Banner>() = Banner::Open(entry.id);
    draw(app, entry);
}

fn redraw(app: &mut App, id: u32) {
    let entry = app.resource::<NotificationStore>().get(id).cloned();
    if let Some(entry) = entry {
        draw(app, entry);
    }
}

pub fn close_shown(app: &mut App) {
    if let Banner::Open(shown) = *app.resource::<Banner>() {
        app.signal(BannerSignal::Closed(shown));
    }
}

fn on_store_changed(app: &mut App, e: &NotificationSignal) {
    if let NotificationSignal::UpdateNotification(id) = e {
        app.signal(BannerSignal::Updated(*id));
        return;
    }
    let Banner::Open(shown) = *app.resource::<Banner>() else {
        return;
    };
    let removed = app.resource::<NotificationStore>().get(shown).is_none();
    if removed {
        app.signal(BannerSignal::Closed(shown));
    }
}
