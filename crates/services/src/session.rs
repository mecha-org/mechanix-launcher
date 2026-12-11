//! The launcher's side of its logind session (mecha-wayland's `logind`,
//! which finds the session and checks it is this user's): the locked hint,
//! a delay inhibitor so the screen locks before the system sleeps, and
//! the session's units stopped when it ends.
//!
//! - logind's `Lock` and `Unlock` on the session (`loginctl lock-session`,
//!   and mxpowerd) arrive as [`LockRequested`] and [`UnlockRequested`].
//! - A `delay` inhibitor for `sleep` is held while awake. `PrepareForSleep`
//!   arrives as [`PrepareForSleep`]: going to sleep, the lockscreen locks
//!   and then answers with [`SleepReady`], which drops the inhibitor so the
//!   system goes on. logind waits for that at most `InhibitDelayMaxSec`.
//!   Waking up takes the inhibitor again.
//! - [`SessionLockChanged`] sets the session's `LockedHint`.
//! - When the session is gone ([`SessionEnded`]),
//!   `mechanix-session-shutdown.target` is started, which stops the
//!   session's units, this one among them. `mechanix-session` does that
//!   itself when the session ends; this covers it being killed before it
//!   could, which would otherwise leave the compositor and shell running
//!   without a seat.
//! - The power key, the `IdleHint` and asking to lock or sleep are
//!   mxpowerd's.

use mecha_wayland::logind::{
    self, Inhibit, InhibitMode, Inhibitor, ReleaseInhibitor, SetLockedHint, TakeInhibitor,
};
pub use mecha_wayland::logind::{
    LockRequested, LockedHintChanged, PrepareForSleep, SessionEnded, UnlockRequested,
};
use mecha_wayland::prelude::*;

pub(crate) const SYSTEMD: &str = "org.freedesktop.systemd1";
pub(crate) const SYSTEMD_PATH: &str = "/org/freedesktop/systemd1";
pub(crate) const SYSTEMD_MANAGER: &str = "org.freedesktop.systemd1.Manager";

/// Stops the session's units, as `mechanix-session` does on its way out.
pub(crate) const SHUTDOWN_TARGET: &str = "mechanix-session-shutdown.target";

/// Held while awake, so the screen locks before the system sleeps.
const SLEEP: Inhibitor = Inhibitor {
    what: Inhibit::Sleep,
    mode: InhibitMode::Delay,
    why: "Lock the screen before sleep",
};

/// Whatever had to happen before sleep has: let the system sleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SleepReady;
impl Signal for SleepReady {}

/// The session is locked, the compositor having confirmed it (`true`), or
/// unlocked (`false`). logind's `LockedHint` follows, and with it
/// mxpowerd's screen saver `GetActive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionLockChanged(pub bool);
impl Signal for SessionLockChanged {}

/// Install after `RingModule` and `DBusModule` with the system and
/// session buses.
pub struct SessionModule;

impl Module for SessionModule {
    fn install(self, app: &mut App) {
        if app.has_resource::<logind::Session>() {
            return;
        }
        app.add_module(logind::SessionModule::default());
        app.signal(TakeInhibitor(SLEEP));
        app.system(|app, _: &SleepReady| app.signal(ReleaseInhibitor(SLEEP)))
            .system(|app, e: &PrepareForSleep| {
                if !e.0 {
                    app.signal(TakeInhibitor(SLEEP));
                }
            })
            .system(|app, e: &SessionLockChanged| app.signal(SetLockedHint(e.0)))
            .system(|app, _: &SessionEnded| {
                eprintln!("[session] the session is gone: starting {SHUTDOWN_TARGET}");
                if let Some(bus) = app.resource_mut::<DBus>().bus(BusId::Session) {
                    bus.object(SYSTEMD, SYSTEMD_PATH).call_no_reply(
                        SYSTEMD_MANAGER,
                        "StartUnit",
                        &(SHUTDOWN_TARGET, "replace-irreversibly"),
                    );
                }
            });
    }
}
