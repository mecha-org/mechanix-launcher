use mecha_wayland::prelude::*;

use super::headsup_queue::HeadsupQueue;
use super::headsup_signal::Drawer;
use crate::headsup::{Banner, show_next};
use crate::notification_store::{Entry, NotificationStore};

const MAX_CAP: usize = 3;

pub fn enqueue(app: &mut App, entry: Entry) {
    if *app.resource::<Drawer>() == Drawer::Open {
        return;
    }
    let mut queue = app.resource_mut::<HeadsupQueue>();
    if queue.len() >= MAX_CAP {
        return;
    }
    queue.push(entry);
    drop(queue);
    if *app.resource::<Banner>() == Banner::Hidden {
        show_next(app);
    }
}

pub fn clear(app: &mut App) {
    app.resource_mut::<HeadsupQueue>().clear();
}

pub fn next(app: &mut App) -> Option<Entry> {
    loop {
        let queued = app.resource_mut::<HeadsupQueue>().pop()?;
        let store = app.resource::<NotificationStore>();
        let Some(entry) = store.get(queued.id) else {
            continue;
        };
        return Some(entry.clone());
    }
}
