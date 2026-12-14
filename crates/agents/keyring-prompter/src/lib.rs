//! The session's system prompter, in the launcher's process: the shell
//! asks for keyring passwords, and anything else prompting through gcr
//! (oo7's daemon unlocking or creating a keyring, gnome-keyring,
//! pinentry-gnome3 for gpg).
//!
//! - `bus`: `org.gnome.keyring.SystemPrompter` on the session bus;
//! - `exchange`: gcr's secret exchange, so the password crosses the bus
//!   encrypted;
//! - `signals`: what the bus side and the dialog say to each other;
//! - `dialog`: the sheet that asks.

mod bus;
mod dialog;
mod exchange;
mod signals;

use mecha_wayland::prelude::*;

pub use bus::{PROMPTER_NAME, PROMPTER_PATH};
pub use signals::{Answer, Kind, PromptAnswered, PromptClosed, PromptShown, Properties};

/// The prompter. Installs after `RingModule`, `DBusModule` with the
/// session bus, the window and presentation modules, the theme, the
/// `Atlas` and the `FontBook`; and before the `KeyboardModule`, so the
/// on-screen keyboard shows over the dialog.
pub struct KeyringPrompterModule;

impl Module for KeyringPrompterModule {
    fn install(self, app: &mut App) {
        if !bus::install(app, BusId::Session) {
            return;
        }
        dialog::install(app);
    }
}
