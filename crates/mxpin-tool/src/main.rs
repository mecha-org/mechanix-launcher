//! `mxpin`: setuid to the user `mxpin`, the one thing that reads or writes
//! the PIN's files (see the `mxpin` crate).
//!
//! It runs for whoever calls it, so it trusts nothing of theirs: not the
//! environment, which its own code never reads (libc runs in its secure
//! mode for a setuid program, and the standard library looks only at
//! `RUST_BACKTRACE`, on a panic, for what to print); not its file
//! descriptors, past stdin, stdout and stderr; not a path. Only its
//! arguments and stdin, and only within limits.
#![allow(unsafe_code)]

mod attempts;
mod hash;
mod store;

use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use mxpin::Exit;
use nix::unistd::User;
use rustix::fs::Mode;
use rustix::process::{geteuid, getuid, umask};
use rustix::time::{ClockId, clock_gettime};
use zeroize::Zeroizing;

use attempts::{Attempts, Now};
use store::{Pin, Store};

/// The system user the tool runs as.
const USER: &str = "mxpin";
/// The most of stdin read: a PIN is 6 digits.
const MAX_PIN: usize = 64;
const USAGE: &str = "usage: status|verify [user] | set|unset <user>";

/// Why a command failed: said on stderr, then [`Exit::Error`].
struct Failed(String);

impl<E: std::fmt::Display> From<E> for Failed {
    fn from(e: E) -> Self {
        Failed(e.to_string())
    }
}

type Result<T> = std::result::Result<T, Failed>;

/// The uid of the user named `name`.
fn uid_of(name: &str) -> Option<u32> {
    User::from_name(name)
        .ok()
        .flatten()
        .map(|user| user.uid.as_raw())
}

/// The name of the account with `uid`.
fn name_of(uid: u32) -> Option<String> {
    User::from_uid(uid.into())
        .ok()
        .flatten()
        .map(|user| user.name)
}

/// Make the process safe to run on a caller's behalf: every inherited
/// descriptor past stdin, stdout and stderr closed; private files. Those
/// three are open already: the standard library reopens any that came
/// closed on `/dev/null` before `main`, so nothing written lands in a file
/// the caller left there.
fn harden() {
    // Its failure is left be: the tool never execs and uses no descriptor
    // it didn't open, so one left open reaches nothing.
    // SAFETY: closes descriptors nothing in the process has taken yet.
    unsafe { libc::syscall(libc::SYS_close_range, 3, u32::MAX, 0) };
    umask(Mode::from_raw_mode(0o077));
}

/// Now, on `CLOCK_BOOTTIME`, in this boot.
fn now() -> Result<Now> {
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    let ts = clock_gettime(ClockId::Boottime);
    Ok(Now {
        boot: boot.trim().to_owned(),
        ms: ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000,
    })
}

/// The PIN on stdin, one trailing newline dropped.
fn read_pin() -> Result<Zeroizing<Vec<u8>>> {
    let mut pin = Zeroizing::new(Vec::with_capacity(MAX_PIN + 1));
    std::io::stdin()
        .take(MAX_PIN as u64 + 1)
        .read_to_end(&mut pin)?;
    if pin.len() > MAX_PIN {
        return Err("the PIN is too long".into());
    }
    if pin.last() == Some(&b'\n') {
        pin.pop();
    }
    Ok(pin)
}

/// `status`: the line on stdout. A wait from another boot restarts here,
/// so it is saved.
fn status(store: &Store) -> Result<Exit> {
    let now = now()?;
    let mut a = store.attempts()?;
    if a.catch_up(&now) {
        store.save_attempts(&a)?;
    }
    let digits = store.pin()?.map_or(0, |p| p.digits);
    println!("{}", a.status(digits, &now).encode());
    Ok(Exit::Ok)
}

/// `verify`: the try counts, saved to the disk, before the PIN is checked,
/// so no answer comes for a try that didn't count. On [`Exit::Wrong`] or
/// [`Exit::Wait`], the [`Status`](mxpin::Status) line goes to stdout.
fn verify(store: &Store, entered: &[u8]) -> Result<Exit> {
    let clock = now()?;
    let (exit, status) = verify_in(store, entered, &clock)?;
    if let Some(status) = status {
        println!("{}", status.encode());
    }
    Ok(exit)
}

fn verify_in(store: &Store, entered: &[u8], now: &Now) -> Result<(Exit, Option<mxpin::Status>)> {
    let Some(pin) = store.pin()? else {
        return Ok((Exit::NotSet, None));
    };
    let mut a = store.attempts()?;
    let caught_up = a.catch_up(now);
    if !a.remaining(now).is_zero() {
        if caught_up {
            store.save_attempts(&a)?;
        }
        return Ok((Exit::Wait, Some(a.status(pin.digits, now))));
    }
    a.fail(now);
    store.save_attempts(&a)?;
    if !hash::verify(&pin.phc, entered)? {
        return Ok((Exit::Wrong, Some(a.status(pin.digits, now))));
    }
    store.save_attempts(&Attempts::default())?;
    Ok((Exit::Ok, None))
}

/// `set`: a PIN, 4 or 6 digits, kept with its length.
fn set(store: &Store, entered: &[u8]) -> Result<Exit> {
    if !hash::well_formed(entered) {
        return Err("a PIN is 4 or 6 digits".into());
    }
    store.set_pin(&Pin {
        phc: hash::hash(entered)?,
        digits: entered.len() as u8,
    })?;
    Ok(Exit::Ok)
}

fn run() -> Result<Exit> {
    let (uid, euid) = (getuid().as_raw(), geteuid().as_raw());
    // Running as the tool's user: the setuid bit is in place.
    if uid_of(USER) != Some(euid) {
        eprintln!("mxpin: not installed setuid {USER}");
        return Ok(Exit::NotSetUp);
    }
    let args = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().map_err(|_| Failed::from(USAGE)))
        .collect::<Result<Vec<String>>>()?;
    let (command, user) = match args.as_slice() {
        [command] => (command.as_str(), uid),
        [command, name] => (command.as_str(), uid_of(name).ok_or("unknown user")?),
        _ => return Err(USAGE.into()),
    };
    if !matches!(command, "status" | "verify" | "set" | "unset") {
        return Err(USAGE.into());
    }
    // Anyone but root asks about themselves only, and only root sets.
    if uid != 0 && (user != uid || matches!(command, "set" | "unset")) {
        return Err("only root sets a PIN, or names another user".into());
    }
    // Stdin is read before the lock is taken: a caller that never closes
    // it holds up no one but itself.
    let entered = match command {
        "verify" | "set" => read_pin()?,
        _ => Zeroizing::new(Vec::new()),
    };
    let name = name_of(user).ok_or("unknown user")?;
    let store = Store::lock(Path::new(store::DIR), user, &name)?;
    match command {
        "status" => status(&store),
        "verify" => verify(&store, &entered),
        "set" => set(&store, &entered),
        _ => {
            store.clear()?;
            Ok(Exit::Ok)
        }
    }
}

fn main() -> ExitCode {
    harden();
    let exit = run().unwrap_or_else(|Failed(e)| {
        eprintln!("mxpin: {e}");
        Exit::Error
    });
    ExitCode::from(exit as u8)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use mxpin::Status;

    use super::*;

    fn test_store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("mxpin-verify-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Store::lock(&dir, 1000, "alice").unwrap()
    }

    fn at(s: u64) -> Now {
        Now {
            boot: "b".into(),
            ms: s * 1000,
        }
    }

    #[test]
    fn verify_reports_updated_status_across_tries_and_wait() {
        let store = test_store("flow");
        assert_eq!(
            verify_in(&store, b"1234", &at(0)).ok(),
            Some((Exit::NotSet, None))
        );

        assert!(matches!(set(&store, b"1234"), Ok(Exit::Ok)));

        let (exit, s) = verify_in(&store, b"0000", &at(10)).ok().unwrap();
        assert_eq!(
            (exit, s),
            (
                Exit::Wrong,
                Some(Status {
                    digits: 4,
                    attempts_left: 2,
                    wait: Duration::ZERO,
                })
            )
        );

        let (exit, s) = verify_in(&store, b"0000", &at(11)).ok().unwrap();
        assert_eq!(exit, Exit::Wrong);
        assert_eq!(s.unwrap().attempts_left, 1);

        let (exit, s) = verify_in(&store, b"0000", &at(12)).ok().unwrap();
        assert_eq!(
            (exit, s),
            (
                Exit::Wrong,
                Some(Status {
                    digits: 4,
                    attempts_left: 0,
                    wait: Duration::from_secs(30),
                })
            )
        );

        // Refused without counting while the wait runs.
        let (exit, s) = verify_in(&store, b"1234", &at(20)).ok().unwrap();
        assert_eq!(
            (exit, s),
            (
                Exit::Wait,
                Some(Status {
                    digits: 4,
                    attempts_left: 0,
                    wait: Duration::from_secs(22),
                })
            )
        );

        // Right PIN after the wait resets attempts.
        assert_eq!(
            verify_in(&store, b"1234", &at(42)).ok(),
            Some((Exit::Ok, None))
        );
        assert_eq!(
            store.attempts().unwrap().status(4, &at(42)).attempts_left,
            3
        );
    }
}
