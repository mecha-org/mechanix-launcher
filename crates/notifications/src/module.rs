use mecha_wayland::prelude::*;

pub struct NotificationsModule;
use crate::{
    dbus::{NotificationServer, on_call},
    dbus_spec::register_notifications_interface,
    headsup::headsup_signal::{
        on_bluetooth_connection, on_notification_added, on_notifications_closed,
        on_notifications_opened, on_wifi_connection,
    },
    media::on_media_signal,
    notification_store::NotificationStore,
    notifications::on_store_changed,
    notify_signal::notify_signal,
    post::{on_post, on_withdraw},
};

impl Module for NotificationsModule {
    fn install(self, app: &mut App) {
        assert!(
            app.resource_mut::<DBus>().bus(BusId::Session).is_some(),
            "Notifications install after dbus session"
        );

        let export_id = register_notifications_interface(app);
        app.insert_resource(NotificationServer { export_id });

        app.system(notify_signal);
        app.system(on_call);
        app.system(on_store_changed);
        app.system(on_media_signal);
        app.system(on_post);
        app.system(on_withdraw);
        app.system(on_notification_added);
        app.system(on_bluetooth_connection);
        app.system(on_wifi_connection);
        app.system(on_notifications_opened);
        app.system(on_notifications_closed);
        crate::headsup::install(app);
        media_widgets::install(app);

        app.init_resource::<NotificationStore>();
        crate::card_icon::install(app);
        crate::sender_app::install(app);
        crate::ongoing::install(app);
        crate::invoke::install(app);
    }
}
