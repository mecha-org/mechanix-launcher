//! Idle: after a while without input, the screen goes off, the session
//! locks a little later, and the system sleeps. Its own module,
//! [`IdleModule`]: leave it out and another idle daemon (swayidle,
//! hypridle) can take over, through logind's lock and the screen's power
//! control as this does.
//!
//! - One ext-idle-notify notification at the timeout for the lock state:
//!   [`IdleSettings::blank_after`], or [`IdleSettings::blank_after_locked`]
//!   while locked. A lock or unlock remakes it at the other timeout; one
//!   that comes while idle (the lock after blanking) waits for the next
//!   activity, so the idle period and its hint carry on.
//! - `idled` turns the screen off ([`crate::screen_power`]) and raises the
//!   session's `IdleHint`. Unlocked, the session locks
//!   [`IdleSettings::lock_after`] later, unless the screen is back on by
//!   then: a quick wake after a timeout asks for nothing. Then, or at once
//!   when locked already, it sleeps as the power key does
//!   ([`power::sleep`](crate::power::sleep)): logind is asked to suspend,
//!   as [`LockSettings::suspend`](crate::LockSettings::suspend) says, so
//!   the lock screen is up when the system wakes. A suspend that is
//!   refused (inhibited) leaves the screen off, the system up.
//! - The screen coming back on, however it does, starts the timer over:
//!   the input in the dark that led there was not activity.
//! - While anyone keeps the screen awake ([`KeepAwake`]: the user from quick
//!   settings, or an app), there is no notification: nothing goes off, and
//!   the session never reports idle. With the screen off, that waits until
//!   it is next on. An idle daemon in this module's place doesn't see
//!   [`KeepAwake`].
//!
//! Without ext-idle-notify, nothing goes off on its own.

use std::time::Duration;

use mecha_wayland::prelude::*;
use services::{KeepAwake, SetIdleHint};

use crate::lock::{self, LockChanged};
use crate::power;
use crate::screen_power::{self, ScreenPowered};

/// When the screen goes off on its own, and the session locks.
/// The defaults are Android's.
#[derive(Debug, Clone, PartialEq)]
pub struct IdleSettings {
    /// Turn the screen off after this long without input; `None` never.
    pub blank_after: Option<Duration>,
    /// [`IdleSettings::blank_after`], while locked.
    pub blank_after_locked: Option<Duration>,
    /// Lock this long after the screen went off for being idle, then
    /// sleep; zero locks as it goes off.
    pub lock_after: Duration,
}

impl Default for IdleSettings {
    fn default() -> Self {
        IdleSettings {
            blank_after: Some(Duration::from_secs(60)),
            blank_after_locked: Some(Duration::from_secs(10)),
            lock_after: Duration::from_secs(5),
        }
    }
}

/// The shell's idle policy. Installs after the
/// [`LockscreenModule`](crate::LockscreenModule).
pub struct IdleModule {
    pub settings: IdleSettings,
}

struct Idle {
    notifier: Option<ExtIdleNotifierV1>,
    seat: WlSeat,
    settings: IdleSettings,
    /// Idle after the lock state's timeout.
    notification: Option<ExtIdleNotificationV1>,
    is_idle: bool,
    /// The lock state changed while idle: remake the notification at the
    /// next activity.
    stale: bool,
    /// The wait from the screen going off to the lock, while it runs.
    grace: Option<Token>,
}
impl Resource for Idle {}

impl Module for IdleModule {
    fn install(self, app: &mut App) {
        let notifier = {
            let (globals, mut wl) = app.query::<(Res<Globals>, ResMut<Wayland>)>();
            globals.bind_if_offered::<ExtIdleNotifierV1>(&mut wl, 1)
        };
        if notifier.is_none() {
            tracing::warn!("no ext_idle_notifier_v1: the screen never goes off on its own");
        }
        let seat = *app.resource::<WlSeat>();
        app.insert_resource(Idle {
            notifier,
            seat,
            settings: self.settings,
            notification: None,
            is_idle: false,
            stale: false,
            grace: None,
        });
        // A launcher that died idle left the hint up.
        app.signal(SetIdleHint(false));
        renotify(app);
        app.system(on_idle)
            .system(on_lock_changed)
            .system(on_keep_awake)
            .system(on_timeout)
            .system(|app, e: &ScreenPowered| {
                if e.0 {
                    // Back on within the grace: no lock.
                    end_grace(app);
                    renotify(app);
                }
            });
    }
}

/// Make the notification for the current lock state, dropping the old.
/// The session is active again: logind counts an idle period from when
/// the hint went up, so it must come down whenever the timer starts over.
fn renotify(app: &mut App) {
    let was_idle = {
        let (mut idle, mut wl) = app.query::<(ResMut<Idle>, ResMut<Wayland>)>();
        if let Some(n) = idle.notification.take() {
            n.destroy(&mut wl);
        }
        std::mem::take(&mut idle.is_idle)
    };
    if was_idle {
        app.signal(SetIdleHint(false));
    }
    let kept_awake = app.has_resource::<KeepAwake>() && app.resource::<KeepAwake>().any();
    let locked = lock::is_locked(app);
    let (mut idle, mut wl) = app.query::<(ResMut<Idle>, ResMut<Wayland>)>();
    idle.stale = false;
    let timeout = if kept_awake {
        None
    } else if locked {
        idle.settings.blank_after_locked
    } else {
        idle.settings.blank_after
    };
    let (Some(notifier), Some(timeout)) = (idle.notifier, timeout) else {
        return;
    };
    let ms = u32::try_from(timeout.as_millis())
        .unwrap_or(u32::MAX)
        .max(1);
    idle.notification = Some(notifier.get_idle_notification(&mut wl, ms, idle.seat));
}

/// Who keeps the screen awake changed. With the screen off, nothing changes
/// until it is next on: that starts the timer over anyway.
fn on_keep_awake(app: &mut App, _: &OnChanged<KeepAwake>) {
    if !screen_power::is_off(app) {
        renotify(app);
    }
}

fn on_idle(app: &mut App, e: &ExtIdleNotificationV1Event) {
    let (n, idled) = match e {
        ExtIdleNotificationV1Event::Idled { idle_notification } => (*idle_notification, true),
        ExtIdleNotificationV1Event::Resumed { idle_notification } => (*idle_notification, false),
    };
    if app.resource::<Idle>().notification != Some(n) {
        return;
    }
    app.resource_mut::<Idle>().is_idle = idled;
    app.signal(SetIdleHint(idled));
    if !idled {
        if app.resource::<Idle>().stale {
            renotify(app);
        }
        return;
    }
    let grace = app.resource::<Idle>().settings.lock_after;
    screen_power::turn_off(app);
    end_grace(app);
    if lock::is_locked(app) || grace.is_zero() {
        power::sleep(app);
        return;
    }
    let (mut idle, mut ring) = app.query::<(ResMut<Idle>, ResMut<Ring>)>();
    idle.grace = Some(ring.timeout(grace));
}

/// Call off the grace, if one runs.
fn end_grace(app: &mut App) {
    let (mut idle, mut ring) = app.query::<(ResMut<Idle>, ResMut<Ring>)>();
    if let Some(t) = idle.grace.take() {
        ring.abandon(t);
    }
}

/// The grace is up with the screen still off: lock, then sleep.
fn on_timeout(app: &mut App, e: &IoEvent) {
    {
        let (mut idle, mut ring) = app.query::<(ResMut<Idle>, ResMut<Ring>)>();
        if idle.grace != Some(e.token) {
            return;
        }
        idle.grace = None;
        ring.finish(e.token);
    }
    power::sleep(app);
}

fn on_lock_changed(app: &mut App, _: &LockChanged) {
    // Locked for being idle: the period goes on. The new timeout applies
    // from the next activity.
    let idle_now = {
        let mut idle = app.resource_mut::<Idle>();
        idle.stale = idle.is_idle;
        idle.is_idle
    };
    if !idle_now {
        renotify(app);
    }
}
