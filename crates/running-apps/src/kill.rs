//! Force closing, as systemd stops a unit: the app is asked to end with
//! SIGTERM, and whatever is left after [`KILL_WAIT`] is killed with
//! SIGKILL. An app that handles SIGTERM gets to save on its way out.
//!
//! A process in an app's own systemd unit (see `apps::app_unit`) ends with
//! the whole unit, helpers and all; any other is signalled alone, since its
//! unit may hold more than the app (a terminal, the launcher), through a
//! pidfd, so the late SIGKILL never reaches a process that took its pid
//! since. Never the launcher itself.

use std::os::fd::OwnedFd;
use std::time::Duration;

use mecha_wayland::prelude::*;
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

/// How long an app has to end on SIGTERM before it is killed.
pub(crate) const KILL_WAIT: Duration = Duration::from_secs(5);

/// What a force close signals.
enum Target {
    /// An app's own unit, every process in it.
    Unit(String),
    /// One process, by its pidfd.
    Process(OwnedFd),
}

impl Target {
    fn process(pid: u32) -> Option<Target> {
        let pid = Pid::from_raw(i32::try_from(pid).ok()?)?;
        pidfd_open(pid, PidfdFlags::empty())
            .ok()
            .map(Target::Process)
    }

    fn signal(&self, app: &mut App, signal: Signal) {
        match self {
            Target::Unit(unit) => {
                if !app.has_resource::<DBus>() {
                    return;
                }
                let mut dbus = app.resource_mut::<DBus>();
                let Some(mut bus) = dbus.bus(BusId::Session) else {
                    return;
                };
                let call = MethodCall::new(
                    "org.freedesktop.systemd1",
                    "/org/freedesktop/systemd1",
                    "org.freedesktop.systemd1.Manager",
                    "KillUnit",
                )
                .body(&(unit.as_str(), "all", signal.as_raw()));
                bus.send_no_reply(call);
            }
            Target::Process(fd) => {
                // A process that has gone fails it, harmlessly.
                let _ = pidfd_send_signal(fd, signal);
            }
        }
    }
}

/// Force closes waiting out [`KILL_WAIT`], by their ring timeouts.
#[derive(Default)]
struct Killing {
    pending: Vec<(Token, Vec<Target>)>,
}
impl Resource for Killing {}

/// Registers the SIGKILL that follows. Safe to call more than once.
pub(crate) fn install(app: &mut App) {
    if app.has_resource::<Killing>() {
        return;
    }
    app.init_resource::<Killing>().system(on_timeout);
}

/// Production killer: SIGTERM to the app's processes now, SIGKILL to
/// what is left after [`KILL_WAIT`]. Without a ring to wait on, SIGKILL
/// at once.
pub(crate) fn kill_processes(app: &mut App, pids: &[u32]) {
    let has_bus =
        app.has_resource::<DBus>() && app.resource_mut::<DBus>().bus(BusId::Session).is_some();
    let mut targets: Vec<Target> = Vec::new();
    for &pid in pids {
        if pid <= 1 || pid == std::process::id() {
            continue;
        }
        let target = match apps::app_unit(pid).filter(|_| has_bus) {
            Some(unit) => {
                let seen = targets
                    .iter()
                    .any(|t| matches!(t, Target::Unit(u) if *u == unit));
                if seen {
                    continue;
                }
                Some(Target::Unit(unit))
            }
            None => Target::process(pid),
        };
        targets.extend(target);
    }
    if !(app.has_resource::<Ring>() && app.has_resource::<Killing>()) {
        for target in &targets {
            target.signal(app, Signal::KILL);
        }
        return;
    }
    for target in &targets {
        target.signal(app, Signal::TERM);
    }
    let token = app.resource_mut::<Ring>().timeout(KILL_WAIT);
    app.resource_mut::<Killing>().pending.push((token, targets));
}

/// The wait is over: SIGKILL to what is left.
fn on_timeout(app: &mut App, e: &IoEvent) {
    let targets = {
        let (mut killing, mut ring) = app.query::<(ResMut<Killing>, ResMut<Ring>)>();
        let Some(at) = killing.pending.iter().position(|(t, _)| *t == e.token) else {
            return;
        };
        let _ = ring.finish(e.token);
        killing.pending.swap_remove(at).1
    };
    for target in &targets {
        target.signal(app, Signal::KILL);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    use super::*;

    #[test]
    fn a_process_that_ignores_sigterm_ends_on_sigkill() {
        let mut child = Command::new("sh")
            .args(["-c", "trap '' TERM; sleep 30"])
            .spawn()
            .unwrap();
        // Let the shell set its trap.
        std::thread::sleep(Duration::from_millis(200));
        let target = Target::process(child.id()).unwrap();
        let mut app = App::new();
        target.signal(&mut app, Signal::TERM);
        std::thread::sleep(Duration::from_millis(200));
        assert!(child.try_wait().unwrap().is_none(), "SIGTERM is ignored");
        target.signal(&mut app, Signal::KILL);
        let status = child.wait().unwrap();
        assert_eq!(status.signal(), Some(Signal::KILL.as_raw()));
    }

    #[test]
    fn a_process_gone_is_signalled_no_more() {
        let mut child = Command::new("true").spawn().unwrap();
        let target = Target::process(child.id()).unwrap();
        child.wait().unwrap();
        let Target::Process(fd) = &target else {
            unreachable!()
        };
        assert_eq!(
            pidfd_send_signal(fd, Signal::TERM),
            Err(rustix::io::Errno::SRCH)
        );
    }
}
