//! The lock screen, in the launcher's process: an `ext_session_lock_v1`
//! lock with a surface on every output, unlocked through PAM. The lock
//! screen itself, input and all, is on the first output only; the others
//! stay black.
//!
//! # Locking
//!
//! logind's `Lock` for the session locks ([`services::LockRequested`]:
//! `loginctl lock-session`, and mxpowerd, for being idle or for the power
//! key), and so does the system going to sleep
//! ([`services::PrepareForSleep`], which waits for the lock before letting
//! the system sleep); none of them when [`LockSettings::enabled`] is off.
//! The launcher starting doesn't lock, as logging in is the login's to
//! guard, unless the session's `LockedHint` says it is locked: the
//! launcher crashed while locked, and the compositor kept the session
//! locked for it to take back. logind's `Unlock` unlocks. The session's
//! `LockedHint` follows the compositor's answer, except a refusal: another
//! client holds the lock, and the hint stays.
//!
//! # Unlocking
//!
//! Each [`Method`] is its own PAM service, run in a worker process (see
//! `auth`) once the user reaches for the lock (a swipe beginning, or a
//! key), so its first prompt is ready by the time the input shows.
//! The UI is the method's: a numpad for [`Method::Pin`], whose arrow sends
//! the PIN, the keyboard for [`Method::Password`]. What PAM says (prompts
//! after the first, faillock's lockout text, errors) is shown as it says
//! it. The PIN and the password are typed, into one input, so one of them
//! runs at a time and the user switches (see `unlock`).
//!
//! The PIN is mxpin's: `pam_mxpin` has the `mxpin` tool check it and count
//! the tries, reports wrong tries over PAM, and sends the worker the status
//! (the PIN's length and any wait) as a binary prompt, which it asked for,
//! so the lock screen counts down any wait with the PIN held meanwhile. A
//! method whose stack reports it unavailable, or fails without asking
//! anything, is skipped until the next lock; with no method left, nothing
//! unlocks but logind. No methods configured at all is a swipe up to unlock, and
//! so is a method that succeeds without asking or saying anything (an
//! account with no password, under `nullok`): the lock never opens by
//! itself. One that said what to do first (`pam_u2f`'s "touch your key")
//! opens on its success, and what it says shows while an answer before it
//! is checked.
//!
//! The password's stack includes the distro's shared auth stack
//! (`password-auth`, `system-auth` or `common-auth`, one file per package
//! format in `resources/pam.d`), so what the system asks of every password
//! login it asks here too. The PIN's doesn't: a factor added there doesn't
//! guard it (see `resources/pam.d/mechanix-lock-pin`).
//!
//! # Power
//!
//! The power key, idle, the screen's power and sleep are mxpowerd's. It
//! locks through logind, as above; holding the key, it asks for the power
//! menu, which is the lock screen's own while locked (see `power`). The
//! lock screen follows its own output's power as the compositor reports it
//! (`OutputPowerChanged`): off, it goes back to its glance screen.
//!
//! The settings are plain structs for now. Which methods are on belongs
//! in the system configuration namespace (written only through polkit).
//! How the lock screen looks and feels is its own namespace,
//! `org.mechanix.lockscreen` (see `schemas/`).

mod auth;
mod base;
mod focus;
mod greeter;
mod lock;
mod power;
mod settings;
mod unlock;
mod view;

use mecha_wayland::prelude::*;

pub use auth::Method;
pub use base::{BUDGET, base_app};
pub use greeter::{GreeterModule, Session};
pub use lock::{LockChanged, is_locked};

/// How the lock screen behaves.
#[derive(Debug, Clone, PartialEq)]
pub struct LockSettings {
    /// Whether the session locks at all. Off, nothing locks it: not
    /// logind (mxpowerd among its callers), nor sleep.
    pub enabled: bool,
    /// The ways to unlock, in order: the first available is offered
    /// first. Empty is a swipe up to unlock.
    pub methods: Vec<Method>,
}

impl Default for LockSettings {
    fn default() -> Self {
        LockSettings {
            enabled: true,
            methods: vec![Method::Pin, Method::Password],
        }
    }
}

/// The lock screen. Installs after `PresentationModule`, the
/// `KeyboardModule`, `TimerModule`, `DBusModule` with the system and
/// session buses, `ConfigModule` and `services::SessionModule`, and after
/// the theme and the `FontBook`.
pub struct LockscreenModule {
    pub settings: LockSettings,
}

impl Module for LockscreenModule {
    fn install(self, app: &mut App) {
        install(app, auth::Backend::Pam, self.settings, false);
    }
}

fn install(app: &mut App, backend: auth::Backend, settings: LockSettings, greeter: bool) {
    app.add_module(OutputPowerModule)
        .add_module(services::PowerModule)
        // The power menu mxpowerd asks for.
        .add_module(services::MxpowerdModule);
    auth::install(app, backend);
    if greeter {
        // The greeter is password-only, so it never reads `org.mechanix.lockscreen`.
        app.init_resource::<settings::LookAndFeel>();
    } else {
        settings::install(app);
    }
    view::install(app);
    unlock::install(app);
    lock::install(app, settings, greeter);
    power::install(app);
}

/// Run the auth worker if this process was started as one. Call first
/// thing in `main`: it does not return when it was.
pub fn run_worker_if_asked() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some(auth::WORKER_ARG) => {
            // Only the services the lock screen's own methods name.
            let service = args
                .next()
                .and_then(|s| Method::ALL.into_iter().find(|m| m.service() == s));
            let Some(method) = service else {
                std::process::exit(2);
            };
            auth::worker::main(method.service());
        }
        Some(auth::GREETD_WORKER_ARG) => {
            let Some(login) = auth::greetd::Login::from_args(args) else {
                std::process::exit(2);
            };
            auth::greetd::main(login);
        }
        _ => {}
    }
}
