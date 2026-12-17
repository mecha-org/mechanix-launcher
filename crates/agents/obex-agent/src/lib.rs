//! The session's OBEX agent, in the launcher's process.
//!
//! obexd asks the registered agent to accept each file a device pushes
//! over Bluetooth (Object Push), and under which name to save it. This
//! crate holds the whole agent:
//!
//! - `signals`: what the parts below say to each other;
//! - `bus`: the exported agent, and its registration with obexd;
//! - `dialog`: the receive sheet;
//! - `notify`: the card telling what arrived;
//! - `folder`: opening the folder of what arrived;
//! - `save`: moving an arrived file to the user's downloads.

mod bus;
mod dialog;
mod folder;
mod notify;
mod save;
mod signals;

use mecha_wayland::prelude::*;

/// The OBEX agent. Installs after `RingModule`, `DBusModule` with the
/// session bus (where obexd lives) and the system bus (where bluetoothd
/// names the sending device), the window and presentation modules,
/// the theme, the `Atlas`, the `FontBook` and `NotificationsModule`.
pub struct ObexAgentModule;

impl Module for ObexAgentModule {
    fn install(self, app: &mut App) {
        if !bus::agent::install(app, BusId::Session, BusId::System) {
            return;
        }
        dialog::install(app);
        notify::install(app);
        bus::register::install(app, BusId::Session);
    }
}
