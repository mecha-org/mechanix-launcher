use mecha_wayland::{
    dbus::{BusName, ExportId, MethodCallReceived},
    prelude::*,
};
use std::env;

use crate::{
    dbus_spec::{self, NOTIFICATIONS_CLOSED},
    notification_store::NotificationStore,
    notify::{Notify, NotifyArgs, append_notifications},
    notify_signal::NotificationSignal::RemoveNotification,
};

pub struct NotificationServer {
    pub export_id: ExportId,
}

pub enum DbusSignal {
    NotificationClosed(u32, u32),
    NotificationReplied(u32, String),
    ActivationToken(BusName, u32, String),
    ActionInvoked(BusName, u32, String),
}

impl Resource for NotificationServer {}

pub fn on_call(app: &mut App, e: &MethodCallReceived) {
    if e.export != app.resource::<NotificationServer>().export_id {
        return;
    }

    match e.call.member().as_str() {
        "GetCapabilities" => {
            app.resource_mut::<DBus>()
                .reply(&e.call, &(CAPABILITIES.to_vec(),));
        }
        "GetServerInformation" => {
            app.resource_mut::<DBus>()
                .reply(&e.call, &server_information());
            return;
        }
        "Notify" => {
            let notify_args: Notify = e.call.args::<NotifyArgs>().unwrap().into();
            let id = append_notifications(app, &notify_args);
            if let Some(entry) = app.resource_mut::<NotificationStore>().get_mut(id) {
                entry.sender = e.call.sender().cloned();
            }
            app.resource_mut::<DBus>().reply(&e.call, &(id,));
        }
        "CloseNotification" => {
            let (id,) = e.call.args::<(u32,)>().unwrap();
            app.signal(RemoveNotification(id, NOTIFICATIONS_CLOSED));
            app.resource_mut::<DBus>().reply(&e.call, &());
        }
        _ => return,
    };
}

const CAPABILITIES: &[&str] = &[
    "actions",
    "body",
    "body-markup",
    "inline-reply",
    "persistence",
];

fn server_information() -> (&'static str, &'static str, &'static str, &'static str) {
    (
        dbus_spec::SERVICE_NAME,
        dbus_spec::VENDOR,
        env!("CARGO_PKG_VERSION"),
        dbus_spec::SPEC_VERSION,
    )
}

pub fn emit_signal(app: &mut App, signal: &DbusSignal) {
    match signal {
        DbusSignal::NotificationClosed(id, reason) => {
            app.resource_mut::<DBus>().session().emit_signal(
                dbus_spec::OBJECT,
                dbus_spec::INTERFACE,
                "NotificationClosed",
                &(id, reason),
            );
        }
        DbusSignal::NotificationReplied(id, text) => {
            let Some(sender) = sender_of(app, *id) else {
                return;
            };
            app.resource_mut::<DBus>().session().emit_signal_to(
                sender,
                dbus_spec::OBJECT,
                dbus_spec::INTERFACE,
                "NotificationReplied",
                &(id, text),
            );
        }
        DbusSignal::ActivationToken(sender, id, token) => {
            app.resource_mut::<DBus>().session().emit_signal_to(
                sender.clone(),
                dbus_spec::OBJECT,
                dbus_spec::INTERFACE,
                "ActivationToken",
                &(id, token),
            );
        }
        DbusSignal::ActionInvoked(sender, id, key) => {
            app.resource_mut::<DBus>().session().emit_signal_to(
                sender.clone(),
                dbus_spec::OBJECT,
                dbus_spec::INTERFACE,
                "ActionInvoked",
                &(id, key),
            );
        }
    }
}

fn sender_of(app: &App, id: u32) -> Option<BusName> {
    app.resource::<NotificationStore>().get(id)?.sender.clone()
}
