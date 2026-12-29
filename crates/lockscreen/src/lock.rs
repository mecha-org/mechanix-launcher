//! The lock itself: when to lock and unlock, the lock windows, the view
//! in the first of them, and sleep waiting on the lock. The conversation
//! the view shows is [`unlock`](mod@crate::unlock)'s.

use ::status_bar::StatusBar;
use keyboard::KeyboardVisibilityChanged;
use mecha_wayland::prelude::*;
use services::{
    LockRequested, LockedHintChanged, PrepareForSleep, SessionLockChanged, SleepReady,
    UnlockRequested,
};

use crate::LockSettings;
use crate::auth;
use crate::settings::LookAndFeel;
use crate::unlock::{self, Unlock};
use crate::view;

/// The lock screen went up (`true`) or came down (`false`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockChanged(pub bool);
impl Signal for LockChanged {}

#[derive(Default)]
struct Lockscreen {
    settings: LockSettings,
    /// greetd's greeter: locked from its first tick, and the run ends
    /// with the lock (see [`crate::GreeterModule`]).
    greeter: bool,
    /// The greeter's lock went up, or was tried.
    greeted: bool,
    /// The lock windows, one per output, while the lock is up. Every output
    /// must be covered; only the first shows the lock screen, the rest stay
    /// black.
    windows: Vec<(WlOutput, NodeId)>,
    /// The lock screen, in the first window: the one place to unlock from,
    /// with the shell's status bar and keys moved into it.
    view: Option<NodeId>,
    /// The shell's nodes moved into the view, each with the parent it goes
    /// back to.
    homes: Vec<(NodeId, NodeId)>,
    locked: bool,
    /// The compositor confirmed the lock. A lock it ends before that, it
    /// refused: another lock holds the session.
    confirmed: bool,
    /// Asked to lock for sleep: say [`SleepReady`] once the compositor
    /// confirms.
    sleep_waiting: bool,
    focus_before: Option<NodeId>,
    /// Caps Lock, as the last key said.
    caps_lock: bool,
}
impl Resource for Lockscreen {}

pub(crate) fn install(app: &mut App, settings: LockSettings, greeter: bool) {
    app.insert_resource(Lockscreen {
        settings,
        greeter,
        ..Lockscreen::default()
    });
    app.system(|app, _: &LockRequested| lock(app))
        // Locked before the launcher (re)started: it crashed while locked,
        // and the compositor kept the session locked for it to take back.
        .system(|app, e: &LockedHintChanged| {
            if e.0 {
                lock(app);
            }
        })
        // The greeter's lock opens only on a login: there is no session
        // behind it to unlock into.
        .system(|app, _: &UnlockRequested| {
            if !app.resource::<Lockscreen>().greeter {
                unlock(app);
            }
        })
        .system(on_prepare_for_sleep)
        .system(|app, _: &SessionLocked| {
            tracing::info!("locked");
            app.resource_mut::<Lockscreen>().confirmed = true;
            app.signal(SessionLockChanged(true));
            release_sleep(app);
        })
        .system(|app, _: &SessionLockFinished| {
            // Refused: another client holds the session's lock, so the
            // session's hint stays as it is.
            let ended = app.resource::<Lockscreen>().confirmed;
            if ended {
                tracing::warn!("the compositor ended the lock");
            } else {
                tracing::warn!("the compositor refused the lock: the session is locked already");
            }
            auth::cancel_all(app);
            tear_down(app, ended);
            // Nothing left to show: greetd starts the greeter again.
            if app.resource::<Lockscreen>().greeter {
                app.signal(Stop::Failure);
            }
        })
        .system(greet)
        .system(on_output_added)
        .system(on_output_removed)
        .system(on_key)
        .system(crate::view::on_intent)
        // The view lays out around the keyboard's keys while they show.
        .system(|app, _: &KeyboardVisibilityChanged| refresh(app));
}

fn spawn_window(app: &mut App, output: WlOutput) -> NodeId {
    let root = app.root();
    app.spawn_with(
        root,
        window()
            .title("lock")
            .layout(LayoutStyle::default().column())
            .clear(Color::BLACK),
        (Role::Lock(output),),
    )
    .id()
}

/// Show the lock screen in the first window, if it isn't up yet: the view,
/// the shell's status bar and keys moved into it, and the keyboard focus.
fn show_view(app: &mut App) {
    let first = {
        let ls = app.resource::<Lockscreen>();
        if !ls.locked || ls.view.is_some() {
            return;
        }
        let Some(&(_, first)) = ls.windows.first() else {
            return;
        };
        first
    };
    // The lock starts with the keyboard down: its field raises it.
    keyboard::hide_keyboard(app);
    let view = view::spawn(app, first);
    let (status, keys, osd_slot, power_slot) = view::slots(app, view);
    let bar = app.widgets::<StatusBar>().next().map(|(id, _)| id);
    let osd_node = osd::layer_osd(app).map(|(_, osd)| osd.id());
    let menu_node = power_menu::layer_menu(app).map(|(_, menu)| menu.id());
    for (node, slot) in [
        (bar, status),
        (keyboard::keys(app), keys),
        (osd_node, osd_slot),
        (menu_node, power_slot),
    ] {
        let Some(node) = node else { continue };
        let home = app.parent(node).expect("a shared node has a parent");
        app.resource_mut::<Lockscreen>().homes.push((node, home));
        app.move_to(node, slot);
    }
    app.resource_mut::<Lockscreen>().view = Some(view);
    app.resource_mut::<KeyboardFocus>().focus(first);
}

/// Take the lock screen down: the shell's nodes go back where they were,
/// then the view goes. Its window stays.
fn drop_view(app: &mut App) {
    let (view, homes) = {
        let mut ls = app.resource_mut::<Lockscreen>();
        (ls.view.take(), std::mem::take(&mut ls.homes))
    };
    for (node, home) in homes {
        if app.is_live(node) && app.is_live(home) {
            app.move_to(node, home);
        }
    }
    if let Some(view) = view {
        app.remove(view);
    }
}

/// Put the lock up: ask the compositor, cover every output, and start the
/// conversation. Nothing when locking is off: a sleep waiting on the lock
/// goes on.
fn lock(app: &mut App) {
    let (locked, enabled) = {
        let ls = app.resource::<Lockscreen>();
        (ls.locked, ls.settings.enabled)
    };
    if !enabled {
        release_sleep(app);
        return;
    }
    if locked {
        return;
    }
    let asked = {
        let (mut session, mut wl) = app.query::<(ResMut<SessionLock>, ResMut<Wayland>)>();
        session.lock(&mut wl)
    };
    if !asked {
        tracing::warn!("the compositor can't lock the session now");
        release_sleep(app);
        return;
    }
    let outputs: Vec<WlOutput> = app.resource::<Outputs>().iter().collect();
    tracing::info!(outputs = outputs.len(), "locking");
    let windows = outputs
        .into_iter()
        .map(|o| (o, spawn_window(app, o)))
        .collect();
    let focus_before = app.resource::<KeyboardFocus>().focused();
    let methods = {
        let mut ls = app.resource_mut::<Lockscreen>();
        ls.windows = windows;
        ls.locked = true;
        ls.focus_before = focus_before;
        ls.settings.methods.clone()
    };
    show_view(app);
    app.signal(LockChanged(true));
    unlock::start(app, methods);
}

/// Take the lock down. The greeter's run ends with it: greetd starts
/// the session it logged in once the greeter is gone.
pub(crate) fn unlock(app: &mut App) {
    if !app.resource::<Lockscreen>().locked {
        return;
    }
    auth::cancel_all(app);
    {
        let (mut session, mut wl) = app.query::<(ResMut<SessionLock>, ResMut<Wayland>)>();
        session.unlock(&mut wl);
    }
    tear_down(app, true);
    if app.resource::<Lockscreen>().greeter {
        app.signal(Stop::Success);
    }
}

/// Forget the lock: the windows, the conversation, the focus. `unlocked`:
/// the session is unlocked now, and its hint says so.
fn tear_down(app: &mut App, unlocked: bool) {
    {
        let mut ls = app.resource_mut::<Lockscreen>();
        ls.locked = false;
        ls.confirmed = false;
    }
    unlock::end(app);
    drop_view(app);
    let (windows, focus) = {
        let mut ls = app.resource_mut::<Lockscreen>();
        (std::mem::take(&mut ls.windows), ls.focus_before.take())
    };
    for (_, w) in windows {
        app.remove(w);
    }
    {
        let mut kf = app.resource_mut::<KeyboardFocus>();
        match focus {
            Some(n) => kf.focus(n),
            None => kf.blur(),
        }
    }
    if unlocked {
        app.signal(SessionLockChanged(false));
    }
    app.signal(LockChanged(false));
    release_sleep(app);
}

fn release_sleep(app: &mut App) {
    if std::mem::take(&mut app.resource_mut::<Lockscreen>().sleep_waiting) {
        app.signal(SleepReady);
    }
}

/// Whether this is greetd's greeter (see [`crate::GreeterModule`]).
pub(crate) fn is_greeter(app: &App) -> bool {
    app.resource::<Lockscreen>().greeter
}

/// Whether the compositor has the lock up. False without the lock
/// screen.
pub fn is_locked(app: &App) -> bool {
    app.has_resource::<Lockscreen>() && app.resource::<Lockscreen>().locked
}

/// The output the lock screen is on, while it is up: the first window's.
pub(crate) fn view_output(app: &App) -> Option<WlOutput> {
    let ls = app.resource::<Lockscreen>();
    ls.view.and(ls.windows.first().map(|w| w.0))
}

/// Show the conversation as it stands.
pub(crate) fn refresh(app: &mut App) {
    let Some(view) = app.resource::<Lockscreen>().view else {
        return;
    };
    let keyboard = keyboard::is_keyboard_visible(app);
    let caps_lock = app.resource::<Lockscreen>().caps_lock;
    let auto_submit = app.resource::<LookAndFeel>().pin_auto_submit;
    let mut model = app
        .resource::<Unlock>()
        .model(caps_lock, keyboard, auto_submit);
    model.greeter = crate::greeter::choices(app);
    view::show(app, view, model);
}

/// Going to sleep: lock first, and let the sleep go once the compositor
/// confirms.
fn on_prepare_for_sleep(app: &mut App, e: &PrepareForSleep) {
    if !e.0 {
        return;
    }
    app.resource_mut::<Lockscreen>().sleep_waiting = true;
    if !app.resource::<Lockscreen>().locked {
        lock(app);
    } else if app.resource::<SessionLock>().state() == LockState::Locked {
        release_sleep(app);
    }
}

/// The greeter's first tick: the lock goes up, on the outputs announced
/// while the app was built (and any later, see [`on_output_added`]). A
/// greeter the compositor won't lock for has nothing to show: its run
/// fails, for greetd to start it again.
fn greet(app: &mut App, _: &Tick) {
    {
        let mut ls = app.resource_mut::<Lockscreen>();
        if !ls.greeter || std::mem::replace(&mut ls.greeted, true) {
            return;
        }
    }
    lock(app);
    if !app.resource::<Lockscreen>().locked {
        tracing::error!("the greeter can't lock the screen");
        app.signal(Stop::Failure);
    }
}

fn on_output_added(app: &mut App, e: &OutputAdded) {
    if !app.resource::<Lockscreen>().locked {
        return;
    }
    let w = spawn_window(app, e.0);
    app.resource_mut::<Lockscreen>().windows.push((e.0, w));
    // The first output back after none: the lock screen with it.
    show_view(app);
    refresh(app);
}

/// An output went: its window goes. The lock screen's own output going
/// takes it to the next first window.
fn on_output_removed(app: &mut App, e: &OutputRemoved) {
    let (gone, had_view) = {
        let mut ls = app.resource_mut::<Lockscreen>();
        let Some(i) = ls.windows.iter().position(|w| w.0 == e.0) else {
            return;
        };
        (ls.windows.remove(i).1, i == 0)
    };
    if had_view {
        // Before the window goes: removing it would free the shell's nodes.
        drop_view(app);
    }
    app.remove(gone);
    if had_view {
        show_view(app);
        refresh(app);
    }
}

/// Caps Lock, from any key: its own press reports the state before it,
/// the next key the new one.
fn on_key(app: &mut App, e: &KeyboardInput) {
    let caps = e.modifiers.caps_lock;
    let changed = {
        let mut ls = app.resource_mut::<Lockscreen>();
        let changed = ls.locked && ls.caps_lock != caps;
        ls.caps_lock = caps;
        changed
    };
    if changed {
        refresh(app);
    }
}
