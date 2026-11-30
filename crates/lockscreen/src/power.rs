//! The power key: a press while the screen is off turns it on; a press
//! and release while it is on locks it, blanks it and suspends; held for
//! [`LONG_PRESS`] while it is on, it opens the power menu instead.
//!
//! - The key (`XF86PowerOff`) is grabbed through [`services::keys`].
//!   Once the compositor confirms the grab, [`TakePowerKey`] has logind
//!   stop handling the key itself; without the grab, logind keeps it.
//! - With the screen off the compositor passes on nothing but grabbed keys
//!   (see [`screen_power`]), so the press is what turns it on.
//! - Sleep waits for the release: a key let go while the system is going
//!   to sleep aborts it, and the release never arrives.
//! - The compositor repeats a held grabbed key; only the first press until
//!   its release counts. A release without a press (the wake press's,
//!   whose press the sleeping system swallowed) does nothing.
//! - The power menu is the lock screen's own while locked, since nothing
//!   else shows then; otherwise it is [`power_menu`]'s window. Locking
//!   closes that one.

use std::time::Duration;

use mecha_wayland::prelude::*;
use power_menu::{ShowPowerMenu, hide_power_menu};
use services::{Key, KeyAction, Suspend, TakePowerKey, grab_key};

use crate::lock::{self, LockChanged, LockNow};
use crate::{screen_power, view};

const POWER: &str = "XF86PowerOff";

/// Held this long, the key opens the power menu.
const LONG_PRESS: Duration = Duration::from_millis(500);

/// How the device sleeps.
struct Sleep {
    /// Suspend (see [`LockSettings::suspend`](crate::LockSettings::suspend)).
    suspend: bool,
}
impl Resource for Sleep {}

/// The key, from a press to its release.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PowerKey {
    #[default]
    Up,
    /// It turned the screen on; its release does nothing more.
    Woke,
    /// The screen was on: its release sleeps, unless its [`LONG_PRESS`]
    /// timeout comes first.
    Sleep(Token),
    /// Held long enough to open the power menu; its release does nothing.
    Menu,
}
impl Resource for PowerKey {}

pub(crate) fn install(app: &mut App, suspend: bool) {
    app.insert_resource(Sleep { suspend });
    if !grab_key(app, POWER) {
        tracing::warn!("no mx_accelerators_v1: logind keeps the power key");
        return;
    }
    app.init_resource::<PowerKey>()
        .system(on_key)
        .system(on_timeout)
        .system(|app: &mut App, e: &LockChanged| {
            if e.0 {
                hide_power_menu(app);
            }
        });
}

fn on_key(app: &mut App, e: &Key) {
    if e.accelerator != POWER {
        return;
    }
    match e.action {
        KeyAction::Grabbed => app.signal(TakePowerKey),
        KeyAction::Failed(error) => {
            tracing::warn!("grabbing the power key failed ({error}): logind keeps it");
        }
        KeyAction::Pressed { .. } => {
            if *app.resource::<PowerKey>() != PowerKey::Up {
                // A repeat.
                return;
            }
            if screen_power::is_off(app) {
                screen_power::turn_on(app);
                *app.resource_mut::<PowerKey>() = PowerKey::Woke;
                return;
            }
            let (mut key, mut ring) = app.query::<(ResMut<PowerKey>, ResMut<Ring>)>();
            *key = PowerKey::Sleep(ring.timeout(LONG_PRESS));
        }
        KeyAction::Released { .. } => {
            let key = std::mem::take(&mut *app.resource_mut::<PowerKey>());
            if let PowerKey::Sleep(hold) = key {
                app.resource_mut::<Ring>().abandon(hold);
                sleep(app);
            }
        }
    }
}

/// Lock, turn the screen off and sleep: the key's press, and idle's end.
pub(crate) fn sleep(app: &mut App) {
    app.signal(LockNow);
    screen_power::turn_off(app);
    if app.resource::<Sleep>().suspend {
        // logind waits for the lock (the sleep delay inhibitor).
        app.signal(Suspend);
    }
}

/// The key is still held at its [`LONG_PRESS`]: open the power menu.
fn on_timeout(app: &mut App, e: &IoEvent) {
    {
        let (mut key, mut ring) = app.query::<(ResMut<PowerKey>, ResMut<Ring>)>();
        if *key != PowerKey::Sleep(e.token) {
            return;
        }
        *key = PowerKey::Menu;
        ring.finish(e.token);
    }
    if lock::is_locked(app) {
        view::open_power_menu(app);
    } else {
        app.signal(ShowPowerMenu);
    }
}
