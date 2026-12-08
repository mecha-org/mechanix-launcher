//! `pam_mxpin.so`: the PIN, for PAM. It holds nothing and checks nothing
//! itself: the `mxpin` tool does (see the `mxpin` crate).
//!
//! `auth`: with no PIN set it ends unavailable (`PAM_AUTHINFO_UNAVAIL`)
//! before asking anything, and while a wait runs it ends with
//! `PAM_MAXTRIES`, also before asking. Otherwise it asks for the PIN
//! (`pam_get_authtok`, so a module before it may have asked already) and
//! has the tool check it. A tool that is missing, not set up, or answers
//! oddly is unavailable too: nothing but the tool's yes is a success. Like
//! `pam_unix`, it asks for a [`FAIL_DELAY`] before the PIN is checked,
//! which libpam runs after a wrong one.
//!
//! Wrong tries and waits are reported as `PAM_ERROR_MSG` (unless
//! `PAM_SILENT` is set). An application that asked for the status (see
//! the `mxpin` crate) gets it as a binary prompt, before the PIN is asked
//! for and on `PAM_MAXTRIES`, to know the PIN's length and any wait.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Command, Stdio};

use mxpin::{
    Exit, Message, PAM_BINARY_PROMPT, PAM_MESSAGES, STATUS, Status, TOOL, format_wait, takes,
    wait_message,
};
use zeroize::Zeroizing;

#[repr(C)]
pub struct PamHandle {
    _private: [u8; 0],
}

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

type ConvFn = unsafe extern "C" fn(
    c_int,
    *mut *const PamMessage,
    *mut *mut PamResponse,
    *mut c_void,
) -> c_int;

#[repr(C)]
struct PamConv {
    conv: Option<ConvFn>,
    appdata_ptr: *mut c_void,
}

unsafe extern "C" {
    fn free(ptr: *mut c_void);
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_get_user(pamh: *mut PamHandle, user: *mut *const c_char, prompt: *const c_char)
    -> c_int;
    fn pam_get_authtok(
        pamh: *mut PamHandle,
        item: c_int,
        authtok: *mut *const c_char,
        prompt: *const c_char,
    ) -> c_int;
    fn pam_getenv(pamh: *mut PamHandle, name: *const c_char) -> *const c_char;
    fn pam_get_item(pamh: *mut PamHandle, item_type: c_int, item: *mut *const c_void) -> c_int;
    fn pam_prompt(
        pamh: *mut PamHandle,
        style: c_int,
        response: *mut *mut c_char,
        fmt: *const c_char,
        ...
    ) -> c_int;
    fn pam_fail_delay(pamh: *mut PamHandle, usec: c_uint) -> c_int;
}

/// The failure delay asked for, in µs: `pam_unix`'s 2 s.
const FAIL_DELAY: c_uint = 2_000_000;

const PAM_SUCCESS: c_int = 0;
const PAM_ERROR_MSG: c_int = 3;
const PAM_CONV: c_int = 5;
const PAM_AUTHTOK: c_int = 6;
const PAM_AUTH_ERR: c_int = 7;
const PAM_AUTHINFO_UNAVAIL: c_int = 9;
const PAM_MAXTRIES: c_int = 11;
const PAM_SILENT: c_int = 0x8000;

/// Run `path` with `args`, `input` on its stdin: how it exited, and what
/// it printed. `None` if it couldn't run, died by a signal or exited with
/// a code that isn't an [`Exit`].
fn run(path: &str, args: &[&str], input: &[u8]) -> Option<(Exit, String)> {
    let mut child = Command::new(path)
        .args(args)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // A tool that refused early may have closed it: its exit says.
    let _ = child.stdin.take()?.write_all(input);
    let out = child.wait_with_output().ok()?;
    let exit = Exit::from_code(out.status.code()?)?;
    Some((exit, String::from_utf8_lossy(&out.stdout).into_owned()))
}

fn wrong_message(status: Option<Status>) -> String {
    match status {
        Some(s) if s.waiting() => {
            format!(
                "Incorrect PIN. Too many attempts; try again in {}.",
                format_wait(s.wait)
            )
        }
        Some(s) if s.attempts_left > 0 => {
            let n = s.attempts_left;
            format!(
                "Incorrect PIN. {n} attempt{} left.",
                if n == 1 { "" } else { "s" }
            )
        }
        _ => "Incorrect PIN.".into(),
    }
}

/// Send `status` as a binary prompt, if the application asked for it in
/// the PAM environment. Nothing the user reads, so `PAM_SILENT` doesn't
/// hold it back; the application's answer is dropped.
///
/// # Safety
///
/// `pamh` is live.
unsafe fn send_status(pamh: *mut PamHandle, status: &Status) {
    // SAFETY: `pamh` is live; the value is libpam's, read at once.
    let asked = unsafe { pam_getenv(pamh, PAM_MESSAGES.as_ptr()) };
    // SAFETY: NUL-terminated, libpam's.
    if asked.is_null()
        || !unsafe { CStr::from_ptr(asked) }
            .to_str()
            .is_ok_and(|a| takes(a, STATUS))
    {
        return;
    }
    let mut item: *const c_void = std::ptr::null();
    // SAFETY: `pamh` is live; `PAM_CONV` is a `pam_conv`, libpam's.
    if unsafe { pam_get_item(pamh, PAM_CONV, &raw mut item) } != PAM_SUCCESS || item.is_null() {
        return;
    }
    // SAFETY: libpam's `pam_conv`, live with the handle.
    let conv = unsafe { &*item.cast::<PamConv>() };
    let Some(converse) = conv.conv else {
        return;
    };
    let data = Message {
        kind: STATUS.into(),
        text: status.encode(),
    }
    .encode();
    let msg = PamMessage {
        msg_style: PAM_BINARY_PROMPT,
        msg: data.as_ptr().cast(),
    };
    let mut msgs: *const PamMessage = &raw const msg;
    let mut resp: *mut PamResponse = std::ptr::null_mut();
    // SAFETY: one message, alive through the call; libpam's convention
    // hands any responses back allocated, freed here.
    unsafe {
        converse(1, &raw mut msgs, &raw mut resp, conv.appdata_ptr);
        if !resp.is_null() {
            if !(*resp).resp.is_null() {
                free((*resp).resp.cast());
            }
            free(resp.cast());
        }
    }
}

/// # Safety
///
/// `pamh` is live.
unsafe fn say_error(pamh: *mut PamHandle, flags: c_int, text: &str) {
    if (flags & PAM_SILENT) != 0 {
        return;
    }
    if let Ok(msg) = CString::new(text) {
        // SAFETY: `%s` formats `msg` verbatim; null `response` expects none.
        unsafe {
            pam_prompt(
                pamh,
                PAM_ERROR_MSG,
                std::ptr::null_mut(),
                c"%s".as_ptr(),
                msg.as_ptr(),
            );
        }
    }
}

/// # Safety
///
/// `pamh` is the live handle libpam passed.
unsafe fn authenticate(pamh: *mut PamHandle, flags: c_int) -> c_int {
    let mut user: *const c_char = std::ptr::null();
    // SAFETY: `pamh` is live; `user` is libpam's, valid until `pam_end`.
    if unsafe { pam_get_user(pamh, &raw mut user, std::ptr::null()) } != PAM_SUCCESS
        || user.is_null()
    {
        return PAM_AUTHINFO_UNAVAIL;
    }
    // SAFETY: NUL-terminated, libpam's.
    let Ok(user) = unsafe { CStr::from_ptr(user) }.to_str() else {
        return PAM_AUTHINFO_UNAVAIL;
    };
    let user = user.to_owned();

    // Before asking: no PIN, or a wait running, ends it here.
    let status = match run(TOOL, &["status", &user], &[]) {
        Some((Exit::Ok, line)) => Status::parse(&line),
        _ => None,
    };
    match status {
        Some(s) if s.set() => {
            // SAFETY: `pamh` is live.
            unsafe { send_status(pamh, &s) };
            if s.waiting() {
                // SAFETY: `pamh` is live.
                unsafe { say_error(pamh, flags, &wait_message(s.wait)) };
                return PAM_MAXTRIES;
            }
        }
        _ => return PAM_AUTHINFO_UNAVAIL,
    }

    let mut tok: *const c_char = std::ptr::null();
    // SAFETY: as above; the token is libpam's, valid until it changes.
    let rc = unsafe { pam_get_authtok(pamh, PAM_AUTHTOK, &raw mut tok, c"PIN".as_ptr()) };
    if rc != PAM_SUCCESS || tok.is_null() {
        return if rc == PAM_SUCCESS { PAM_AUTH_ERR } else { rc };
    }
    // SAFETY: NUL-terminated, libpam's.
    let pin = Zeroizing::new(unsafe { CStr::from_ptr(tok) }.to_bytes().to_vec());
    // SAFETY: `pamh` is live.
    unsafe { pam_fail_delay(pamh, FAIL_DELAY) };
    match run(TOOL, &["verify", &user], &pin) {
        Some((Exit::Ok, _)) => PAM_SUCCESS,
        Some((Exit::Wrong, out)) => {
            // SAFETY: `pamh` is live.
            unsafe { say_error(pamh, flags, &wrong_message(Status::parse(&out))) };
            PAM_AUTH_ERR
        }
        Some((Exit::Wait, out)) => {
            if let Some(s) = Status::parse(&out) {
                // SAFETY: `pamh` is live.
                unsafe {
                    send_status(pamh, &s);
                    if s.waiting() {
                        say_error(pamh, flags, &wait_message(s.wait));
                    }
                }
            }
            PAM_MAXTRIES
        }
        _ => PAM_AUTHINFO_UNAVAIL,
    }
}

/// # Safety
///
/// Called by libpam with its handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pam_sm_authenticate(
    pamh: *mut PamHandle,
    flags: c_int,
    _argc: c_int,
    _argv: *const *const c_char,
) -> c_int {
    // A panic must never unwind into libpam, nor be anything but a no.
    // SAFETY: as the caller promises.
    catch_unwind(AssertUnwindSafe(|| unsafe { authenticate(pamh, flags) }))
        .unwrap_or(PAM_AUTHINFO_UNAVAIL)
}

/// No credentials to set.
///
/// # Safety
///
/// Called by libpam; touches nothing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pam_sm_setcred(
    _pamh: *mut PamHandle,
    _flags: c_int,
    _argc: c_int,
    _argv: *const *const c_char,
) -> c_int {
    PAM_SUCCESS
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn only_a_known_exit_is_an_answer() {
        assert!(run("/nonexistent/mxpin", &["status"], &[]).is_none());
        // Killed mid-check, or a code the tool never gives: no answer.
        assert!(run("/bin/sh", &["-c", "kill -9 $$"], &[]).is_none());
        assert!(run("/bin/sh", &["-c", "exit 101"], &[]).is_none());
        let (exit, out) = run("/bin/sh", &["-c", "echo hi; exit 1"], &[]).unwrap();
        assert_eq!((exit, out.as_str()), (Exit::Wrong, "hi\n"));
    }

    #[test]
    fn messages_describe_remaining_tries_and_waits() {
        assert_eq!(
            wrong_message(Some(Status {
                digits: 4,
                attempts_left: 2,
                wait: Duration::ZERO,
            })),
            "Incorrect PIN. 2 attempts left."
        );
        assert_eq!(
            wrong_message(Some(Status {
                digits: 4,
                attempts_left: 1,
                wait: Duration::ZERO,
            })),
            "Incorrect PIN. 1 attempt left."
        );
        assert_eq!(
            wrong_message(Some(Status {
                digits: 4,
                attempts_left: 0,
                wait: Duration::from_secs(30),
            })),
            "Incorrect PIN. Too many attempts; try again in 30 seconds."
        );
        assert_eq!(wrong_message(None), "Incorrect PIN.");
    }
}
