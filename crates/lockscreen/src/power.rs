//! The power menu, when mxpowerd asks for it (the power key held,
//! [`PowerMenuRequested`]): the lock screen's own while locked, since
//! nothing else shows then; otherwise [`power_menu`]'s window. Locking
//! closes that one.
//!
//! The key itself, and what pressing it does, is mxpowerd's.

use mecha_wayland::prelude::*;
use power_menu::{ShowPowerMenu, hide_power_menu};
use services::PowerMenuRequested;

use crate::lock::{self, LockChanged};
use crate::view;

pub(crate) fn install(app: &mut App) {
    app.system(|app: &mut App, _: &PowerMenuRequested| {
        if lock::is_locked(app) {
            view::open_power_menu(app);
        } else {
            app.signal(ShowPowerMenu);
        }
    })
    .system(|app: &mut App, e: &LockChanged| {
        if e.0 {
            hide_power_menu(app);
        }
    });
}
