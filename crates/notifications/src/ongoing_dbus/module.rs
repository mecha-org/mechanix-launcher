use mecha_wayland::prelude::*;

use super::bus::{on_call, on_property_set, unexport};
use super::registry::Registry;
use crate::dbus::NotificationServer;
use crate::notify_signal::NotificationSignal;

pub struct OngoingNotificationsModule;

impl Module for OngoingNotificationsModule {
    fn install(self, app: &mut App) {
        assert!(
            app.has_resource::<NotificationServer>(),
            "OngoingNotificationsModule installs after NotificationsModule"
        );
        app.init_resource::<Registry>()
            .system(on_call)
            .system(on_property_set)
            .system(on_removed);
    }
}

fn on_removed(app: &mut App, e: &NotificationSignal) {
    let NotificationSignal::RemoveNotification(id, _) = e else {
        return;
    };
    unexport(app, *id);
}
