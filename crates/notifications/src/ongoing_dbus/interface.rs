use mecha_wayland::dbus::{BusName, PropMap};
use mecha_wayland::prelude::*;

use super::objects;
use super::progress::object::Progress;
use crate::image;
use crate::notification_store::{NotificationStore, Source};
use crate::notify::Notification;

const PROGRESS: &str = "progress";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OngoingKind {
    Progress,
}

impl OngoingKind {
    pub const ALL: &[Self] = &[Self::Progress];

    pub fn name(self) -> &'static str {
        match self {
            Self::Progress => PROGRESS,
        }
    }

    pub fn parse(kind: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.name() == kind)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardPlace {
    Drawer,
    Banner,
}

pub struct Details {
    pub app_name: String,
    pub app_icon: String,
    pub title: String,
}

impl Details {
    pub fn new(app_name: String, app_icon: String, title: String) -> Self {
        Self {
            app_name,
            app_icon,
            title,
        }
    }

    pub fn add_entry(self, app: &mut App, kind: OngoingKind) -> u32 {
        let image = image::select(&PropMap::new(), &self.app_icon);
        let notification = Notification {
            app_name: self.app_name,
            app_icon: self.app_icon,
            summary: self.title,
            image,
            ..Default::default()
        };
        app.resource_mut::<NotificationStore>()
            .add(notification, Source::Ongoing(kind))
    }

    pub fn set_owner(app: &mut App, notification_id: u32, sender: Option<BusName>) {
        let mut store = app.resource_mut::<NotificationStore>();
        let Some(entry) = store.get_mut(notification_id) else {
            return;
        };
        entry.sender = sender;
    }

    pub fn drop_entry(app: &mut App, notification_id: u32) {
        app.resource_mut::<NotificationStore>()
            .remove(notification_id);
    }
}

pub fn spawn_view<W: Widget>(
    s: &mut Spawner<'_, W>,
    parent: NodeId,
    kind: OngoingKind,
    notification_id: u32,
    place: CardPlace,
) {
    match kind {
        OngoingKind::Progress => {
            objects::spawn_view::<Progress, W>(s, parent, notification_id, place)
        }
    }
}
