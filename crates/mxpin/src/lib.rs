//! mxpin: the lock screen's PIN, kept where the user can't read it.
//!
//! A PIN is short: whoever can read its hash tries every PIN offline in
//! seconds, and whoever can write its attempt count resets it. So neither
//! lives with the user. The `mxpin` tool, setuid to the system user `mxpin`,
//! is the one thing that reads or writes them, in `/var/lib/mechanix/mxpin`
//! (0700): per user, `<uid>.hash`, the PIN's Argon2id hash, its length and
//! the account's name (a PIN left by a deleted account doesn't unlock the
//! next one given its uid), and `<uid>.attempts`, the failures and any
//! wait. This crate is the
//! callers' side: the commands, their answers and where the tool is. The
//! tool is the `mxpin-tool` package.
//!
//! - `status [user]`: one line on stdout, a [`Status`].
//! - `verify [user]`: the PIN on stdin; on a wrong try or an active wait,
//!   one [`Status`] line on stdout; the answer is the exit code, an [`Exit`].
//! - `set <user>`, `unset <user>`: root only; `set` reads the PIN on stdin.
//!
//! A caller other than root names only itself, or no one. `pam_mxpin` runs
//! `status` and `verify` for PAM and says why a try failed
//! (`PAM_ERROR_MSG`), as any PAM application shows.
//!
//! # The status, over PAM
//!
//! An application that draws its own PIN entry (the lock screen) wants the
//! [`Status`] too: the PIN's length, and any wait to count down. PAM's
//! channel for what the user doesn't read is the binary prompt
//! (`PAM_BINARY_PROMPT`), which an application must understand, so it
//! asks for it: it sets [`PAM_MESSAGES`] in the PAM environment to the
//! kinds it takes, [`STATUS`] among them. Then `pam_mxpin` sends the status
//! as a [`Message`], before asking for the PIN and when a wait refuses
//! it. An application that doesn't ask gets only the text.
//!
//! # Attempts
//!
//! The [`ATTEMPTS`]th wrong try in a row starts a wait, and so does every
//! wrong try after it, the waits growing the more there are (see
//! `wait_ms`, in the tool); a right PIN ends it all. A try counts before
//! the PIN is checked, so killing the tool or cutting the power mid-check
//! doesn't take it back. The waits run on `CLOCK_BOOTTIME`, never the wall
//! clock, and a reboot restarts one rather than ending it.
//!
//! # Installing
//!
//! `packaging/nfpm` is the recipe: `nfpm.yaml` for the files and
//! `postinstall.sh` for the user, the state directory and the setuid bit.
//! Without the setuid bit the tool refuses to run ([`Exit::NotSetUp`]): the
//! PIN is unavailable, and nothing unlocks with it.

use std::ffi::CStr;
use std::time::Duration;

/// Where the tool is installed: `MXPIN_TOOL` at build time, or the default.
pub const TOOL: &str = match option_env!("MXPIN_TOOL") {
    Some(path) => path,
    None => "/usr/libexec/mechanix/mxpin",
};

/// Wrong tries in a row until one starts a wait.
pub const ATTEMPTS: u32 = 3;

/// How many digits a PIN may have.
pub const LENGTHS: [usize; 2] = [4, 6];
/// The longest PIN.
pub const MAX_DIGITS: usize = 6;

/// The PAM environment variable an application sets to the kinds of
/// [`Message`] it takes, space-separated, before `pam_authenticate`.
pub const PAM_MESSAGES: &CStr = c"MXPIN_PAM_MESSAGES";

/// The kind of [`Message`] that carries a [`Status`].
pub const STATUS: &str = "status";

/// Linux-PAM's `PAM_BINARY_PROMPT` message style.
pub const PAM_BINARY_PROMPT: i32 = 7;

/// Whether `messages`, the value of [`PAM_MESSAGES`], takes `kind`.
pub fn takes(messages: &str, kind: &str) -> bool {
    messages.split(' ').any(|k| k == kind)
}

/// A binary prompt's data, laid out as Linux-PAM lays out binary prompts:
/// the whole message's length (4 bytes, big-endian, these included), a
/// control byte ([`Message::CONTROL`]), then the kind, a NUL, and the text
/// it carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub kind: String,
    pub text: String,
}

impl Message {
    /// The control byte of every message.
    pub const CONTROL: u8 = 1;
    /// The length and the control byte.
    const HEADER: usize = 5;

    pub fn encode(&self) -> Vec<u8> {
        let len = Self::HEADER + self.kind.len() + 1 + self.text.len();
        let mut out = Vec::with_capacity(len);
        out.extend_from_slice(&u32::try_from(len).unwrap_or(u32::MAX).to_be_bytes());
        out.push(Self::CONTROL);
        out.extend_from_slice(self.kind.as_bytes());
        out.push(0);
        out.extend_from_slice(self.text.as_bytes());
        out
    }

    /// The length a message's header gives, to read it whole; `None` if
    /// `header` is short, or the length couldn't be a message's.
    pub fn len(header: &[u8]) -> Option<usize> {
        let len = u32::from_be_bytes(header.get(..4)?.try_into().ok()?);
        let len = usize::try_from(len).ok()?;
        (Self::HEADER..=MAX_MESSAGE).contains(&len).then_some(len)
    }

    /// What [`Message::encode`] made; `None` for anything else.
    pub fn decode(bytes: &[u8]) -> Option<Message> {
        if Self::len(bytes)? != bytes.len() || bytes[4] != Self::CONTROL {
            return None;
        }
        let data = &bytes[Self::HEADER..];
        let nul = data.iter().position(|&b| b == 0)?;
        Some(Message {
            kind: String::from_utf8(data[..nul].to_vec()).ok()?,
            text: String::from_utf8(data[nul + 1..].to_vec()).ok()?,
        })
    }
}

/// The longest [`Message`] read: a status is far shorter.
pub const MAX_MESSAGE: usize = 4096;

/// What a wait of `wait` left says.
pub fn wait_message(wait: Duration) -> String {
    format!("Too many attempts. Try again in {}.", format_wait(wait))
}

/// What is left of a wait, as words: `45 seconds` up to a minute, then whole
/// minutes up to an hour, then whole hours; rounded up.
pub fn format_wait(d: Duration) -> String {
    let s = d.as_secs() + u64::from(d.subsec_nanos() > 0);
    let (n, unit) = if s <= 60 {
        (s, "second")
    } else if s <= 60 * 60 {
        (s.div_ceil(60), "minute")
    } else {
        (s.div_ceil(60 * 60), "hour")
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// The PIN's state, as `status` prints it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// How many digits the PIN has, one of [`LENGTHS`]; 0 when none is set.
    pub digits: u8,
    /// Tries left before a wrong one starts a wait: one, once the waits
    /// have begun; none while a wait runs.
    pub attempts_left: u32,
    /// What is left of the wait; zero when none runs.
    pub wait: Duration,
}

impl Status {
    /// One line, without its newline: `digits=4 left=2 wait_ms=0`.
    /// Sub-millisecond waits round up so an active wait never encodes as `0`
    /// or expires after a caller's `wait_ms` timer.
    pub fn encode(&self) -> String {
        format!(
            "digits={} left={} wait_ms={}",
            self.digits,
            self.attempts_left,
            self.wait.as_nanos().div_ceil(1_000_000)
        )
    }

    /// The line `encode` makes; `None` for anything else.
    pub fn parse(line: &str) -> Option<Status> {
        let mut fields = line.trim_end().split(' ');
        let mut field = |key: &str| {
            fields
                .next()?
                .strip_prefix(key)?
                .strip_prefix('=')
                .map(str::to_owned)
        };
        let digits: u8 = field("digits")?.parse().ok()?;
        if digits != 0 && !LENGTHS.contains(&usize::from(digits)) {
            return None;
        }
        let attempts_left = field("left")?.parse().ok()?;
        let wait = Duration::from_millis(field("wait_ms")?.parse().ok()?);
        if fields.next().is_some() {
            return None;
        }
        Some(Status {
            digits,
            attempts_left,
            wait,
        })
    }

    /// A PIN is set.
    pub fn set(&self) -> bool {
        self.digits != 0
    }

    /// A wait runs: no PIN is checked until it ends.
    pub fn waiting(&self) -> bool {
        !self.wait.is_zero()
    }
}

/// The tool's exit codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Exit {
    /// The right PIN; or done, for the other commands.
    Ok = 0,
    /// The wrong PIN. It counted.
    Wrong = 1,
    /// A wait runs: nothing was checked, and nothing counted.
    Wait = 2,
    /// No PIN is set.
    NotSet = 3,
    /// The tool isn't installed setuid to `mxpin`.
    NotSetUp = 4,
    /// Anything else: bad arguments, storage, a PIN `set` refused.
    Error = 5,
}

impl Exit {
    const ALL: [Exit; 6] = [
        Exit::Ok,
        Exit::Wrong,
        Exit::Wait,
        Exit::NotSet,
        Exit::NotSetUp,
        Exit::Error,
    ];

    /// The exit for a process's exit code.
    pub fn from_code(code: i32) -> Option<Exit> {
        usize::try_from(code)
            .ok()
            .and_then(|i| Exit::ALL.get(i))
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_round_trips() {
        for s in [
            Status {
                digits: 4,
                attempts_left: 2,
                wait: Duration::ZERO,
            },
            Status {
                digits: 0,
                attempts_left: 3,
                wait: Duration::ZERO,
            },
            Status {
                digits: 6,
                attempts_left: 0,
                wait: Duration::from_millis(59_250),
            },
        ] {
            assert_eq!(Status::parse(&s.encode()), Some(s));
            assert_eq!(Status::parse(&format!("{}\n", s.encode())), Some(s));
        }
        assert_eq!(
            Status::parse("digits=6 left=3 wait_ms=0").map(|s| (s.digits, s.set())),
            Some((6, true))
        );
        assert_eq!(
            Status::parse("digits=0 left=3 wait_ms=0").map(|s| s.set()),
            Some(false)
        );
        let sub_ms = Status {
            digits: 4,
            attempts_left: 0,
            wait: Duration::from_nanos(1),
        };
        assert_eq!(
            Status::parse(&sub_ms.encode()).map(|s| s.wait),
            Some(Duration::from_millis(1))
        );
    }

    #[test]
    fn junk_is_no_status() {
        for line in [
            "",
            "digits=4 left=x wait_ms=0",
            "left=1 digits=4 wait_ms=0",
            "digits=4 left=1 wait_ms=0 more=1",
            "digits=4 left=1",
            "left=1 wait_ms=0",
            "digits=5 left=1 wait_ms=0",
            "digits=-4 left=1 wait_ms=0",
            "set=1 digits=4 left=1 wait_ms=0",
        ] {
            assert_eq!(Status::parse(line), None, "{line:?}");
        }
    }

    #[test]
    fn a_message_round_trips() {
        let m = Message {
            kind: STATUS.into(),
            text: "digits=4 left=3 wait_ms=0".into(),
        };
        let bytes = m.encode();
        assert_eq!(&bytes[..4], &(bytes.len() as u32).to_be_bytes());
        assert_eq!(bytes[4], Message::CONTROL);
        assert_eq!(Message::len(&bytes), Some(bytes.len()));
        assert_eq!(Message::decode(&bytes), Some(m));
    }

    #[test]
    fn junk_is_no_message() {
        let good = Message {
            kind: STATUS.into(),
            text: "x".into(),
        }
        .encode();
        let mut wrong_control = good.clone();
        wrong_control[4] = 9;
        let mut no_nul = good.clone();
        let nul = no_nul.iter().rposition(|&b| b == 0).unwrap();
        no_nul.remove(nul);
        no_nul[3] -= 1;
        for bytes in [
            &good[..good.len() - 1],
            &[0, 0, 0, 2, 1][..],
            &wrong_control[..],
            &no_nul[..],
        ] {
            assert_eq!(Message::decode(bytes), None, "{bytes:?}");
        }
        assert_eq!(Message::len(&[0, 1, 0, 0]), None, "longer than a message");
    }

    #[test]
    fn an_application_says_which_kinds_it_takes() {
        assert!(takes("status", STATUS));
        assert!(takes("other status", STATUS));
        assert!(!takes("statuses", STATUS));
        assert!(!takes("", STATUS));
    }

    #[test]
    fn waits_read_as_words() {
        assert_eq!(
            wait_message(Duration::from_secs(30)),
            "Too many attempts. Try again in 30 seconds."
        );
        let at = |ms| format_wait(Duration::from_millis(ms));
        assert_eq!(at(0), "0 seconds");
        assert_eq!(at(1), "1 second");
        assert_eq!(at(60_000), "60 seconds");
        assert_eq!(at(60_001), "2 minutes");
        assert_eq!(at(582_000), "10 minutes");
        assert_eq!(at(3_600_000), "60 minutes");
        assert_eq!(at(3_600_001), "2 hours");
        assert_eq!(at(86_400_000), "24 hours");
    }
}
