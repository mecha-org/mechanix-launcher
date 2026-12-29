use mecha_wayland::prelude::*;

use super::banner::BannerSignal;
use super::headsup_queue::HeadsupQueue;
use super::headsup_signal::Drawer;
use crate::notification_store::{Entry, NotificationStore};

const MAX_CAP: usize = 3;

pub fn enqueue(app: &mut App, entry: Entry) {
    if *app.resource::<Drawer>() == Drawer::Open {
        return;
    }
    let urgency = entry.urgency();
    let mut queue = app.resource_mut::<HeadsupQueue>();
    // display all critical notifications
    if queue.len() >= MAX_CAP && urgency.droppable() {
        return;
    }
    queue.push(urgency, entry.id);
    drop(queue);
    app.signal(BannerSignal::Arrived);
}

pub fn clear(app: &mut App) {
    app.resource_mut::<HeadsupQueue>().clear();
}

pub fn next(app: &mut App) -> Option<Entry> {
    loop {
        let id = app.resource_mut::<HeadsupQueue>().pop()?;
        let store = app.resource::<NotificationStore>();
        let Some(entry) = store.get(id) else {
            continue;
        };
        return Some(entry.clone());
    }
}
