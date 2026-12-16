//! `org.freedesktop.impl.portal.Notification`: apps' notifications sent
//! through the portal.
//!
//! The frontend passes each app's `AddNotification` and
//! `RemoveNotification` on, with the app's ID; they become the
//! notifications panel's `PostNotification` and `WithdrawNotification`.
//! A button pressed, a tap or a reply sent on its card comes back as
//! `PortalActionInvoked`, which `bus` passes to the app.
//!
//! - `bus`: the interface.
//! - `icon`: a notification's own icon.
//! - `parse`: the portal's notification as a card.
//! - `sender`: the sending app's name and icon.

mod bus;
mod icon;
mod parse;
mod sender;

use mecha_wayland::prelude::*;

/// Serve the interface on `bus`; false if exporting failed.
pub(crate) fn install(app: &mut App, bus: BusId) -> bool {
    let (data_dirs, icon_dirs) = apps::host_sources();
    app.insert_resource(sender::Installed {
        data_dirs,
        icon_dirs,
    });
    bus::install(app, bus)
}
