//! The session's NetworkManager secret agent, in the launcher's process.
//!
//! NetworkManager asks the registered secret agent for a secret it does
//! not have, such as a Wi-Fi password. This crate holds the whole agent
//!
//! - `signals`: what the parts below say to each other;
//! - `bus`: the exported agent, and its registration with NetworkManager;
//! - `dialog`: the password sheet.

mod bus;
mod dialog;
mod signals;

use mecha_wayland::prelude::*;

/// The NetworkManager secret agent. Installs after `RingModule`,
/// `DBusModule` with the system bus, the window and presentation
/// modules, the theme, the `Atlas` and the `FontBook`; and before the
/// `KeyboardModule`, so the on-screen keyboard shows over the dialog.
pub struct NetworkAgentModule;

impl Module for NetworkAgentModule {
    fn install(self, app: &mut App) {
        if !bus::agent::install(app, BusId::System) {
            return;
        }
        dialog::install(app);
        bus::register::install(app, BusId::System);
    }
}
