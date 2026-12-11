//! The session's OBEX agent, in the launcher's process.
//!
//! obexd asks the registered agent to accept each file a device pushes
//! over Bluetooth (Object Push), and under which name to save it. This
//! crate holds the whole agent:
//!
//! - `signals`: what the parts below say to each other;
//! - `bus`: the exported agent, and its registration with obexd.

mod bus;
mod signals;

use mecha_wayland::prelude::*;

/// The OBEX agent. Installs after `RingModule` and `DBusModule` with the
/// session bus, where obexd lives.
pub struct ObexAgentModule;

impl Module for ObexAgentModule {
    fn install(self, app: &mut App) {
        if !bus::agent::install(app, BusId::Session) {
            return;
        }
        bus::register::install(app, BusId::Session);
    }
}
