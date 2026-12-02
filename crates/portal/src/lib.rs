//! The session's xdg-desktop-portal backend, in the launcher's process.
//!
//! xdg-desktop-portal (the frontend) takes apps' portal calls and passes
//! the parts that need the desktop's UI to a backend: this crate. It owns
//! [`BUS_NAME`] on the session bus. See `plan.md` for what comes next.

mod name;

use mecha_wayland::prelude::*;

/// The backend's well-known name.
pub const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.mechanix";

/// The portal backend. Installs after `RingModule` and `DBusModule` with
/// the session bus.
pub struct PortalModule;

impl Module for PortalModule {
    fn install(self, app: &mut App) {
        name::install(app, BusId::Session);
    }
}
