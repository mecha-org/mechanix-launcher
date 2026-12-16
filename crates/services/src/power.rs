//! System power-off, restart and suspend through systemd-logind on the
//! system bus.
use mecha_wayland::prelude::*;

use crate::logind::{LOGIND, MANAGER, MANAGER_PATH};
use crate::session::{SHUTDOWN_TARGET, SYSTEMD, SYSTEMD_MANAGER, SYSTEMD_PATH};

/// Request an interactive power-off (logind may prompt for authorization).
pub struct PowerOff;
impl Signal for PowerOff {}

/// Request an interactive reboot (logind may prompt for authorization).
pub struct Restart;
impl Signal for Restart {}

/// Suspend now. logind still waits for its delay inhibitors, such as the
/// session's lock before sleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Suspend;
impl Signal for Suspend {}

/// End this graphical session cleanly through systemd's
/// `mechanix-session-shutdown.target`, falling back to logind's
/// `TerminateSession` when running outside the systemd user session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogOut;
impl Signal for LogOut {}

struct PowerStatus {
    pending: Option<(CallId, &'static str)>,
    logout: Option<CallId>,
}
impl Resource for PowerStatus {}

/// Install after `RingModule` and `DBusModule::new().system()` (and
/// `.session()` for systemd user-session logout).
pub struct PowerModule;
impl Module for PowerModule {
    fn install(self, app: &mut App) {
        if app.has_resource::<PowerStatus>() {
            return;
        }
        app.insert_resource(PowerStatus {
            pending: None,
            logout: None,
        });
        app.system(on_power_off)
            .system(on_restart)
            .system(|app, _: &Suspend| {
                let call =
                    MethodCall::new(LOGIND, MANAGER_PATH, MANAGER, "Suspend").body(&(false,));
                if let Some(mut bus) = app.resource_mut::<DBus>().bus(BusId::System) {
                    bus.send_no_reply(call);
                }
            })
            .system(on_log_out)
            .system(on_reply)
            .system(on_disconnect);
    }
}

fn on_power_off(app: &mut App, _: &PowerOff) {
    request(app, "PowerOff");
}

fn on_restart(app: &mut App, _: &Restart) {
    request(app, "Reboot");
}

// FIXME: this ends the session at once: apps are killed with no chance to
// save. Power-off, reboot and the logout still to come should share one
// session ending flow, offered over D-Bus so a terminal can ask for it too:
// ask the apps first (the portal's Inhibit monitor; whoever holds a logout
// inhibitor goes in a prompt to go ahead or cancel), ask each window to
// close and wait a little, and only then ask logind.
fn request(app: &mut App, method: &'static str) {
    if app.resource::<PowerStatus>().pending.is_some() {
        return;
    }
    // The `interactive` argument alone is not enough: logind only asks polkit
    // to prompt when the message header allows interactive authorization.
    let call = {
        let mut dbus = app.resource_mut::<DBus>();
        dbus.bus(BusId::System).map(|mut bus| {
            bus.send(
                MethodCall::new(LOGIND, MANAGER_PATH, MANAGER, method)
                    .body(&(true,))
                    .allow_interactive_auth(),
            )
        })
    };
    let Some(call) = call else {
        return;
    };
    app.resource_mut::<PowerStatus>().pending = Some((call, method));
}

/// End the graphical session through `systemd --user`
/// (`mechanix-session-shutdown.target`), so apps (`After=graphical-session.target`)
/// and session services stop cleanly in order before `mechanix-session` exits.
/// Falls back to logind's `TerminateSession` when no session bus is connected
/// or the shutdown target is unavailable.
fn on_log_out(app: &mut App, _: &LogOut) {
    if app.resource::<PowerStatus>().logout.is_some() {
        return;
    }
    let call = {
        let mut dbus = app.resource_mut::<DBus>();
        dbus.bus(BusId::Session).map(|mut bus| {
            let msg = MethodCall::new(SYSTEMD, SYSTEMD_PATH, SYSTEMD_MANAGER, "StartUnit")
                .body(&(SHUTDOWN_TARGET, "replace-irreversibly"));
            bus.send(msg)
        })
    };
    match call {
        Some(id) => app.resource_mut::<PowerStatus>().logout = Some(id),
        None => terminate_session(app),
    }
}

/// Fallback when not running under `mechanix-session`: ask logind to
/// terminate the session named in `XDG_SESSION_ID` (or `auto`).
fn terminate_session(app: &mut App) {
    let id = std::env::var("XDG_SESSION_ID")
        .ok()
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| "auto".into());
    let call =
        MethodCall::new(LOGIND, MANAGER_PATH, MANAGER, "TerminateSession").body(&(id.as_str(),));
    if let Some(mut bus) = app.resource_mut::<DBus>().bus(BusId::System) {
        bus.send_no_reply(call);
    }
}

fn on_reply(app: &mut App, event: &MethodReply) {
    if app.resource::<PowerStatus>().logout == Some(event.call) {
        app.resource_mut::<PowerStatus>().logout = None;
        if let Err(error) = &event.result {
            eprintln!(
                "[power] starting {SHUTDOWN_TARGET} failed ({error:?}), falling back to TerminateSession"
            );
            terminate_session(app);
        }
        return;
    }
    let Some((call, method)) = app.resource::<PowerStatus>().pending else {
        return;
    };
    if call != event.call {
        return;
    }
    app.resource_mut::<PowerStatus>().pending = None;
    if let Err(error) = &event.result {
        eprintln!("[power] {method} failed: {error:?}");
    }
}

fn on_disconnect(app: &mut App, event: &BusDisconnected) {
    let mut status = app.resource_mut::<PowerStatus>();
    match event.bus {
        BusId::System => status.pending = None,
        BusId::Session => status.logout = None,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_off_is_sent_once_until_reply_or_disconnect() {
        let (mut app, _peer) = crate::test_bus::system_bus();
        app.add_module(PowerModule);

        app.signal(PowerOff);
        app.flush();
        let (first, method) = app.resource::<PowerStatus>().pending.unwrap();
        assert_eq!(method, "PowerOff");
        app.signal(PowerOff);
        app.flush();
        assert_eq!(app.resource::<PowerStatus>().pending, Some((first, method)));

        app.signal(Restart);
        app.flush();
        assert_eq!(app.resource::<PowerStatus>().pending, Some((first, method)));

        app.signal(MethodReply {
            call: first,
            result: Ok(Message::method_return(first.serial)),
        });
        app.flush();
        assert_eq!(app.resource::<PowerStatus>().pending, None);

        app.signal(Restart);
        app.flush();
        let (second, method) = app.resource::<PowerStatus>().pending.unwrap();
        assert_ne!(second, first);
        assert_eq!(method, "Reboot");
        app.signal(BusDisconnected { bus: BusId::System });
        app.flush();
        assert_eq!(app.resource::<PowerStatus>().pending, None);
    }

    #[test]
    fn log_out_starts_session_shutdown_target_once() {
        let (mut app, _sys, _ses) = crate::test_bus::both_buses();
        app.add_module(PowerModule);

        app.signal(LogOut);
        app.flush();
        let first = app.resource::<PowerStatus>().logout.unwrap();
        // A second LogOut while the shutdown start job is in flight is ignored.
        app.signal(LogOut);
        app.flush();
        assert_eq!(app.resource::<PowerStatus>().logout, Some(first));

        // On success, the in-flight logout clears.
        app.signal(MethodReply {
            call: first,
            result: Ok(Message::method_return(first.serial)),
        });
        app.flush();
        assert_eq!(app.resource::<PowerStatus>().logout, None);
    }

    #[test]
    fn log_out_falls_back_to_terminate_session_on_error() {
        let (mut app, _sys, _ses) = crate::test_bus::both_buses();
        app.add_module(PowerModule);

        app.signal(LogOut);
        app.flush();
        let call = app.resource::<PowerStatus>().logout.unwrap();
        app.signal(MethodReply {
            call,
            result: Err(CallError::Remote {
                name: "org.freedesktop.systemd1.NoSuchUnit".into(),
                message: "not found".into(),
            }),
        });
        app.flush();
        assert_eq!(app.resource::<PowerStatus>().logout, None);
    }
}
