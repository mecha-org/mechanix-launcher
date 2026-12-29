use mecha_wayland::prelude::*;

use super::bus::{self, OngoingRoot};
use super::objects::{self, Objects};
use super::progress::action::on_action_tapped;
use super::progress::object::Progress;
use crate::notification_store::NotificationStore;
use crate::notify_signal::NotificationSignal;

pub struct OngoingNotificationsModule;

impl Module for OngoingNotificationsModule {
    fn install(self, app: &mut App) {
        assert!(
            app.has_resource::<NotificationStore>(),
            "OngoingNotificationsModule installs after NotificationsModule"
        );
        //TODO:  Better add install() to Progress
        app.init_resource::<Objects<Progress>>()
            .system(objects::on_call::<Progress>)
            .system(objects::on_property_set::<Progress>)
            .system(objects::on_owner_changed::<Progress>)
            .system(on_action_tapped)
            .system(on_removed);

        let Some(export) = bus::register(app) else {
            return;
        };
        app.insert_resource(OngoingRoot { export });
        app.system(bus::on_call);
    }
}

fn on_removed(app: &mut App, e: &NotificationSignal) {
    match e {
        NotificationSignal::RemoveNotification(..)
        | NotificationSignal::CloseAllNotifications
        | NotificationSignal::CloseGroupNotifications(_) => objects::prune::<Progress>(app),
        _ => {}
    }
}
