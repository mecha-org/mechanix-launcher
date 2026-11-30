//! The lock screen, in the launcher's process: an `ext_session_lock_v1`
//! lock with a surface on every output, unlocked through PAM. The lock
//! screen itself, input and all, is on the first output only; the others
//! stay black.
//!
//! # Locking
//!
//! [`LockNow`] locks. So do logind's `Lock` for the session
//! ([`services::LockRequested`]: `loginctl lock-session`,
//! `HandlePowerKey=lock`), the system going to sleep
//! ([`services::PrepareForSleep`], which waits for the lock before letting
//! the system sleep) and going idle (after [`IdleSettings::lock_after`]);
//! none of them when [`LockSettings::enabled`] is off.
//! The launcher starting doesn't lock: logging in is the login's to guard.
//! logind's `Unlock` unlocks. The session's `LockedHint` follows the
//! compositor's answer, except a refusal: the session is locked already
//! (by a lock whose client died), and the hint stays.
//!
//! # Unlocking
//!
//! Each [`Method`] is its own PAM service, run in a worker process (see
//! [`auth`]) once the user reaches for the lock (a swipe beginning, or a
//! key), so its first prompt is ready by the time the input shows.
//! The UI is the method's: a numpad for [`Method::Pin`], whose arrow sends
//! the PIN, the keyboard for [`Method::Password`]. What PAM says (prompts
//! after the first, faillock's lockout text, errors) is shown as it says
//! it. The PIN and the password are typed, into one input, so one of them
//! runs at a time and the user switches (see [`unlock`]).
//!
//! The PIN is mxpin's: `pam_mxpin` has the `mxpin` tool check it and count
//! the tries, reports wrong tries over PAM, and sends the worker the status
//! (the PIN's length and any wait) as a binary prompt, which it asked for,
//! so the lock screen counts down any wait with the PIN held meanwhile. A
//! method whose stack reports it unavailable, or fails without asking
//! anything, is skipped until the next lock; with no method left, nothing
//! unlocks but logind. No methods configured at all is a swipe up to unlock, and
//! so is a method that succeeds without asking anything (an account with
//! no password, under `nullok`): the lock never opens by itself.
//!
//! The password's stack includes the distro's shared auth stack
//! (`password-auth`, `system-auth` or `common-auth`, one file per package
//! format in `resources/pam.d`), so what the system asks of every password
//! login it asks here too. The PIN's doesn't: a factor added there doesn't
//! guard it (see `resources/pam.d/mechanix-lock-pin`).
//!
//! # The power key
//!
//! Grabbed from the compositor, and taken from logind once grabbed (see
//! [`power`]): a press while the screen is off turns it on; a press and
//! release while it is on locks, turns the screen off and suspends;
//! holding it while it is on opens the power menu, in the lock screen
//! while locked. The screen's power is [`screen_power`]'s, which follows
//! what the compositor reports, whoever turned it off.
//!
//! # Idle
//!
//! [`IdleModule`], a module of its own: after
//! [`IdleSettings::blank_after`] idle (ext-idle-notify), the screen goes
//! off; [`IdleSettings::lock_after`] later, unless it is back on, the
//! session locks and the system is asked to sleep (see [`idle`]). logind's
//! `IdleAction` is left alone. Without the module, another idle daemon can
//! lock through logind and turn the screen off through
//! wlr-output-power-management; the power key still turns it back on.
//!
//! The settings are plain structs for now. Which methods are on belongs
//! in the system configuration namespace (written only through polkit),
//! the timeouts in the desktop namespace. How the lock screen looks and
//! feels is its own namespace, `org.mechanix.lockscreen` (see
//! `schemas/`).

mod auth;
mod idle;
mod lock;
mod power;
mod screen_power;
mod settings;
mod unlock;
mod view;

use mecha_wayland::prelude::*;

pub use auth::Method;
pub use idle::{IdleModule, IdleSettings};
pub use lock::{LockChanged, LockNow};

/// How the lock screen behaves.
#[derive(Debug, Clone, PartialEq)]
pub struct LockSettings {
    /// Whether the session locks at all. Off, nothing locks it: not
    /// [`LockNow`], logind, sleep or idle.
    pub enabled: bool,
    /// The ways to unlock, in order: the first available is offered
    /// first. Empty is a swipe up to unlock.
    pub methods: Vec<Method>,
    /// Suspend when the power key or idle puts the device to sleep. Off
    /// (the default, as not every device resumes), it locks and turns the
    /// screen off, and the system stays up.
    pub suspend: bool,
}

impl Default for LockSettings {
    fn default() -> Self {
        LockSettings {
            enabled: true,
            methods: vec![Method::Pin, Method::Password],
            suspend: false,
        }
    }
}

/// The lock screen. Installs after `PresentationModule`, the
/// `KeyboardModule`, `TimerModule`, `DBusModule` with the system bus,
/// `ConfigModule` and `services::SessionModule`, and after the theme and
/// the `FontBook`.
pub struct LockscreenModule {
    pub settings: LockSettings,
}

impl Module for LockscreenModule {
    fn install(self, app: &mut App) {
        app.add_module(OutputsModule)
            .add_module(services::PowerModule);
        auth::install(app);
        settings::install(app);
        view::install(app);
        screen_power::install(app);
        unlock::install(app);
        let suspend = self.settings.suspend;
        lock::install(app, self.settings);
        power::install(app, suspend);
    }
}

/// Run the auth worker if this process was started as one. Call first
/// thing in `main`: it does not return when it was.
pub fn run_worker_if_asked() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(auth::WORKER_ARG) {
        return;
    }
    // Only the services the lock screen's own methods name.
    let service = args
        .next()
        .and_then(|s| Method::ALL.into_iter().find(|m| m.service() == s));
    let Some(method) = service else {
        std::process::exit(2);
    };
    auth::worker::main(method.service());
}
