use mecha_wayland::prelude::*;
use services::{
    BluetoothConnectionChanged, DeviceConnection, WifiConnection, WifiConnectionChanged,
};

use crate::headsup::SHOW_FOR;
use crate::image::Image;
use crate::markup::Markup;
use crate::millis::Millis;
use crate::notification_store::NotificationStore;
use crate::notify::{Notification, Notify, append_notifications};
use crate::notify_signal::NotificationSignal;

use super::{backpressure, banner};

const BLUETOOTH: &str = "Bluetooth";
const UNNAMED_DEVICE: &str = "Device";
const WIFI: &str = "Wi-Fi";
const UNNAMED_NETWORK: &str = "Network";
const CONNECTED: &str = "Connected";
const DISCONNECTED: &str = "Disconnected";

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Drawer {
    #[default]
    Closed,
    Open,
}
impl Resource for Drawer {}

pub struct NotificationsOpened;
impl Signal for NotificationsOpened {}

pub struct NotificationsClosed;
impl Signal for NotificationsClosed {}

pub fn on_notifications_opened(app: &mut App, _: &NotificationsOpened) {
    *app.resource_mut::<Drawer>() = Drawer::Open;
    backpressure::clear(app);
    banner::close_shown(app);
}

pub fn on_notifications_closed(app: &mut App, _: &NotificationsClosed) {
    *app.resource_mut::<Drawer>() = Drawer::Closed;
}

pub fn on_notification_added(app: &mut App, e: &NotificationSignal) {
    let NotificationSignal::AddNotification(id, _) = e else {
        return;
    };
    show(app, *id);
}

pub fn show(app: &mut App, id: u32) {
    let Some(entry) = app.resource::<NotificationStore>().get(id).cloned() else {
        return;
    };
    backpressure::enqueue(app, entry);
}

pub fn on_bluetooth_connection(app: &mut App, e: &BluetoothConnectionChanged) {
    use assets::icons::bluetooth;
    let (name, state, icon) = match &e.0 {
        DeviceConnection::Connected(name) => (name, CONNECTED, bluetooth::CONNECTED),
        DeviceConnection::Disconnected(name) => (name, DISCONNECTED, bluetooth::SLASH),
    };
    let summary = name.clone().unwrap_or_else(|| UNNAMED_DEVICE.into());
    post_connection(app, BLUETOOTH, summary, state, icon);
}

pub fn on_wifi_connection(app: &mut App, e: &WifiConnectionChanged) {
    use assets::icons::wifi;
    let (ssid, state, icon) = match &e.0 {
        WifiConnection::Connected(ssid) => (ssid, CONNECTED, wifi::HIGH),
        WifiConnection::Disconnected(ssid) => (ssid, DISCONNECTED, wifi::SLASH),
    };
    let summary = ssid.clone().unwrap_or_else(|| UNNAMED_NETWORK.into());
    post_connection(app, WIFI, summary, state, icon);
}

fn post_connection(app: &mut App, source: &str, summary: String, state: &str, icon: &'static [u8]) {
    let notification = Notification {
        app_name: source.into(),
        summary,
        body: Markup::parse(state),
        image: Some(Image::Glyph(icon)),
        expire_timeout: Some(Millis(SHOW_FOR.as_millis() as u32)),
        ..Default::default()
    };
    let notify = Notify {
        replaces_id: None,
        notification,
    };
    append_notifications(app, &notify);
}
