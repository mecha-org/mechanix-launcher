use mecha_wayland::prelude::*;
use services::{BluetoothConnectionChanged, DeviceConnection};

use crate::headsup::{SHOW_FOR, show_next};
use crate::markup::Markup;
use crate::millis::Millis;
use crate::notification_store::NotificationStore;
use crate::notify::{Notification, Notify, append_notifications};
use crate::notify_signal::NotificationSignal;

use super::headsup_queue::{Banner, HeadsupQueue};

const BLUETOOTH: &str = "Bluetooth";
const UNNAMED_DEVICE: &str = "Device";

pub fn on_notification_added(app: &mut App, e: &NotificationSignal) {
    let NotificationSignal::AddNotification(id, _) = e else {
        return;
    };
    let Some(entry) = app.resource::<NotificationStore>().get(*id).cloned() else {
        return;
    };
    let mut queue = app.resource_mut::<HeadsupQueue>();
    queue.push(entry);
    let banner = queue.banner;
    drop(queue);
    if banner == Banner::Hidden {
        show_next(app);
    }
}

pub fn on_bluetooth_connection(app: &mut App, e: &BluetoothConnectionChanged) {
    let (name, state) = match &e.0 {
        DeviceConnection::Connected(name) => (name, "Connected"),
        DeviceConnection::Disconnected(name) => (name, "Disconnected"),
    };
    let summary = name.clone().unwrap_or_else(|| UNNAMED_DEVICE.into());
    let notification = Notification {
        app_name: BLUETOOTH.into(),
        summary,
        body: Markup::parse(state),
        expire_timeout: Some(Millis(SHOW_FOR.as_millis() as u32)),
        ..Default::default()
    };
    let notify = Notify {
        replaces_id: None,
        notification,
    };
    append_notifications(app, &notify);
}
