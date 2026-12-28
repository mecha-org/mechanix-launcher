//! The session's xdg-desktop-portal backend, in the launcher's process.
//!
//! xdg-desktop-portal (the frontend) takes apps' portal calls and passes
//! the parts that need the desktop's UI to a backend: this crate. It owns
//! [`BUS_NAME`] on the session bus and serves each portal interface at
//! [`PORTAL_PATH`]:
//!
//! - `appchooser`: `org.freedesktop.impl.portal.AppChooser`;
//! - `notification`: `org.freedesktop.impl.portal.Notification`;
//! - `settings`: `org.freedesktop.impl.portal.Settings`, the desktop's
//!   appearance.
//!
//! The frontend finds this backend through `resources/mechanix.portal`,
//! installed with the launcher, and picks it for the interfaces
//! mechanix-session's `mechanix-portals.conf` routes to `mechanix`, when
//! `XDG_CURRENT_DESKTOP=mechanix`.

mod appchooser;
mod name;
mod notification;
mod settings;

use mecha_wayland::prelude::*;

/// The backend's well-known name.
pub const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.mechanix";
/// Where every portal interface is served.
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
/// The name xdg-desktop-portal owns: the only caller each interface takes.
pub(crate) const FRONTEND: &str = "org.freedesktop.portal.Desktop";
/// The answer to any other caller.
pub(crate) const ACCESS_DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";

/// The portal backend. Installs after `RingModule`, `DBusModule` with
/// the session bus, the window and presentation modules, the theme, the
/// `Atlas` and the `FontBook`.
pub struct PortalModule;

impl Module for PortalModule {
    fn install(self, app: &mut App) {
        // Served before the name is asked for, so no call finds it missing.
        let chooser = appchooser::install(app, BusId::Session);
        let notification = notification::install(app, BusId::Session);
        let settings = settings::install(app, BusId::Session);
        if chooser || notification || settings {
            name::install(app, BusId::Session);
        }
    }
}
