//! The power menu, when mxpowerd asks for it (the power key held,
//! [`PowerMenuRequested`]): the shell's one menu, in its window unlocked
//! and taken into the lock surface while locked (see `view::slots`).
//! Locking closes it.
//!
//! The key itself, and what pressing it does, is mxpowerd's.

use mecha_wayland::prelude::*;
use power_menu::{ShowPowerMenu, hide_power_menu};
use services::PowerMenuRequested;

use crate::lock::LockChanged;

pub(crate) fn install(app: &mut App) {
    app.system(|app: &mut App, _: &PowerMenuRequested| {
        app.signal(ShowPowerMenu);
    })
    .system(|app: &mut App, e: &LockChanged| {
        if e.0 {
            hide_power_menu(app);
        }
    });
}
