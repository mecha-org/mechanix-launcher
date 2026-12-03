//! The session's xdg-desktop-portal backend, in the launcher's process.
//!
//! xdg-desktop-portal (the frontend) takes apps' portal calls and passes
//! the parts that need the desktop's UI to a backend: this crate. It owns
//! [`BUS_NAME`] on the session bus and serves each portal interface at
//! [`PORTAL_PATH`]:
//!
//! - `appchooser`: `org.freedesktop.impl.portal.AppChooser`.
//!
//! The frontend finds this backend through `resources/mechanix.portal`,
//! and picks it for the interfaces `resources/mechanix-portals.conf`
//! names, when `XDG_CURRENT_DESKTOP=mechanix`. See `plan.md` for what
//! comes next.

mod appchooser;
mod name;

use mecha_wayland::prelude::*;

/// The backend's well-known name.
pub const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.mechanix";
/// Where every portal interface is served.
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

/// The portal backend. Installs after `RingModule`, `DBusModule` with
/// the session bus, the window and presentation modules, the theme, the
/// `Atlas` and the `FontBook`.
pub struct PortalModule;

impl Module for PortalModule {
    fn install(self, app: &mut App) {
        // Served before the name is asked for, so no call finds it missing.
        if !appchooser::install(app, BusId::Session) {
            return;
        }
        name::install(app, BusId::Session);
    }
}
