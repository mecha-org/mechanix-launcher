//! The greeter's auth worker: the login is greetd's, over its IPC socket
//! (`GREETD_SOCK`), and this relays it to the greeter as a PAM worker
//! would (see [`super::worker`]): greetd's questions as prompts, its info
//! and error text as notes, and how it ended as the [`Outcome`].
//!
//! greetd runs the PAM stack itself, as root, so the login checks whatever
//! the system's login checks; the greeter only types into it. A success
//! here has greetd start the session, which it does once the greeter
//! exits.
//!
//! The protocol: each message is a native-endian `u32` length, then that
//! much JSON (`greetd-ipc(7)`). One login at a time: greetd keeps one a
//! worker left half done when it went (cancelled, or killed with the
//! greeter), so each worker cancels any first.

use std::io::{self, Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::{UnixDatagram, UnixStream};

use mecha_wayland::prelude::Secret;
use rustix::process::{
    DumpableBehavior, Signal, set_dumpable_behavior, set_parent_process_death_signal,
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use super::wire::{self, FromWorker, Outcome};

/// The environment variable greetd names its socket in.
const SOCKET_ENV: &str = "GREETD_SOCK";

/// The longest reply read: greetd's are a question or a line of error.
const MAX_REPLY: usize = 64 * 1024;

/// Who logs in, and into what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    /// The account's name.
    pub user: String,
    /// The session's command line, as a shell reads it: greetd runs it
    /// with `sh -c "exec …"`.
    pub command: String,
    /// `NAME=value` pairs for the session, set before PAM opens it, so
    /// they reach `pam_systemd` (`XDG_SESSION_TYPE`, …).
    pub env: Vec<String>,
}

impl Login {
    /// The worker's arguments after [`super::GREETD_WORKER_ARG`].
    pub(crate) fn to_args(&self) -> Vec<String> {
        let mut args = vec![self.user.clone(), self.command.clone()];
        args.extend(self.env.iter().cloned());
        args
    }

    /// The login from the worker's arguments, as [`Login::to_args`] made
    /// them.
    pub(crate) fn from_args(mut args: impl Iterator<Item = String>) -> Option<Login> {
        Some(Login {
            user: args.next()?,
            command: args.next()?,
            env: args.collect(),
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request<'a> {
    CreateSession {
        username: &'a str,
    },
    PostAuthMessageResponse {
        response: Option<&'a str>,
    },
    StartSession {
        cmd: [&'a str; 1],
        env: &'a [String],
    },
    CancelSession,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ErrorType {
    Error,
    AuthError,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum MessageType {
    Visible,
    Secret,
    Info,
    Error,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Response {
    Success,
    Error {
        error_type: ErrorType,
        description: String,
    },
    AuthMessage {
        auth_message_type: MessageType,
        auth_message: String,
    },
}

/// Send `request` and read greetd's reply. The request's bytes, which
/// may hold an answer, are wiped once sent: they are written into one
/// buffer sized up front, so no growing leaves a copy behind.
fn call<S: Read + Write>(greetd: &mut S, request: &Request<'_>) -> io::Result<Response> {
    let answer = match request {
        Request::PostAuthMessageResponse { response } => response.map_or(0, str::len),
        _ => 0,
    };
    // JSON escapes a byte to at most six.
    let mut body = Vec::with_capacity(256 + 6 * answer);
    let written = serde_json::to_writer(&mut body, request).map_err(io::Error::other);
    let sent = written.and_then(|()| {
        let len = u32::try_from(body.len()).map_err(io::Error::other)?;
        greetd.write_all(&len.to_ne_bytes())?;
        greetd.write_all(&body)
    });
    body.zeroize();
    sent?;
    let mut len = [0u8; 4];
    greetd.read_exact(&mut len)?;
    let len = u32::from_ne_bytes(len) as usize;
    if len > MAX_REPLY {
        return Err(io::Error::other("greetd's reply is too long"));
    }
    let mut reply = vec![0u8; len];
    greetd.read_exact(&mut reply)?;
    serde_json::from_slice(&reply).map_err(io::Error::other)
}

/// The greeter's side: prompts out, answers back.
trait Greeter {
    fn send(&self, m: &FromWorker) -> bool;
    /// Ask, and wait for the answer. `None` if the greeter is gone or
    /// sent something else.
    fn ask(&self, secret: bool, text: String) -> Option<Secret>;
}

struct Socket(UnixDatagram);

impl Greeter for Socket {
    fn send(&self, m: &FromWorker) -> bool {
        self.0.send(&m.encode()).is_ok()
    }

    fn ask(&self, secret: bool, text: String) -> Option<Secret> {
        if !self.send(&FromWorker::Prompt { secret, text }) {
            return None;
        }
        let mut packet = Secret::from(vec![0u8; wire::MAX_PACKET]);
        let n = self.0.recv(packet.as_bytes_mut()).ok()?;
        let answer = wire::decode_answer(&packet.as_bytes()[..n])?;
        Some(Secret::from(answer.to_vec()))
    }
}

/// One login: greetd's conversation to its end, then the session started.
fn run<S: Read + Write>(greetd: &mut S, login: &Login, greeter: &impl Greeter) -> Outcome {
    match converse(greetd, login, greeter) {
        Ok(outcome) => outcome,
        Err(e) => {
            // Before the greeter's logging: its stderr, the journal.
            eprintln!("greetd: {e}");
            // Gone half way: the next worker cancels what is left.
            Outcome::Error
        }
    }
}

fn converse<S: Read + Write>(
    greetd: &mut S,
    login: &Login,
    greeter: &impl Greeter,
) -> io::Result<Outcome> {
    // A login an earlier worker left half done; none is fine too.
    call(greetd, &Request::CancelSession)?;
    let mut reply = call(
        greetd,
        &Request::CreateSession {
            username: &login.user,
        },
    )?;
    loop {
        match reply {
            Response::AuthMessage {
                auth_message_type,
                auth_message,
            } => {
                let secret = match auth_message_type {
                    MessageType::Info => {
                        greeter.send(&FromWorker::Info(auth_message));
                        None
                    }
                    MessageType::Error => {
                        greeter.send(&FromWorker::Error(auth_message));
                        None
                    }
                    kind => {
                        let Some(answer) = greeter.ask(kind == MessageType::Secret, auth_message)
                        else {
                            call(greetd, &Request::CancelSession)?;
                            return Ok(Outcome::Error);
                        };
                        Some(answer)
                    }
                };
                // JSON carries text: an answer that isn't can't be sent.
                let response = match &secret {
                    Some(s) => match std::str::from_utf8(s.as_bytes()) {
                        Ok(text) => Some(text),
                        Err(_) => {
                            call(greetd, &Request::CancelSession)?;
                            return Ok(Outcome::Failed);
                        }
                    },
                    None => None,
                };
                reply = call(greetd, &Request::PostAuthMessageResponse { response })?;
            }
            Response::Success => break,
            Response::Error {
                error_type: ErrorType::AuthError,
                ..
            } => return Ok(Outcome::Failed),
            Response::Error { description, .. } => {
                greeter.send(&FromWorker::Error(description));
                return Ok(Outcome::Error);
            }
        }
    }
    let started = call(
        greetd,
        &Request::StartSession {
            cmd: [&login.command],
            env: &login.env,
        },
    )?;
    Ok(match started {
        Response::Success => Outcome::Success,
        Response::Error { description, .. } => {
            greeter.send(&FromWorker::Error(description));
            Outcome::Error
        }
        Response::AuthMessage { .. } => {
            call(greetd, &Request::CancelSession)?;
            Outcome::Error
        }
    })
}

/// The worker's `main`: one login, then exit.
pub fn main(login: Login) -> ! {
    // As the PAM worker: killed with the greeter, and nothing of it
    // readable from outside.
    let _ = set_parent_process_death_signal(Some(Signal::KILL));
    let _ = set_dumpable_behavior(DumpableBehavior::NotDumpable);
    // SAFETY: the greeter hands the socket over as stdin; nothing else in
    // this process owns fd 0.
    let greeter = Socket(UnixDatagram::from(unsafe { OwnedFd::from_raw_fd(0) }));
    let outcome = match std::env::var_os(SOCKET_ENV) {
        Some(path) => match UnixStream::connect(&path) {
            Ok(mut greetd) => run(&mut greetd, &login, &greeter),
            Err(e) => {
                eprintln!("connecting to greetd: {e}");
                Outcome::Error
            }
        },
        None => {
            eprintln!("not greetd's greeter: no {SOCKET_ENV}");
            Outcome::Error
        }
    };
    greeter.send(&FromWorker::Done(outcome));
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::os::unix::net::UnixStream;

    use super::*;

    /// A greeter that answers each prompt from a list, and keeps what it
    /// was told.
    #[derive(Default)]
    struct Script {
        answers: RefCell<VecDeque<&'static str>>,
        told: RefCell<Vec<FromWorker>>,
    }

    impl Greeter for Script {
        fn send(&self, m: &FromWorker) -> bool {
            self.told.borrow_mut().push(m.clone());
            true
        }

        fn ask(&self, secret: bool, text: String) -> Option<Secret> {
            self.told
                .borrow_mut()
                .push(FromWorker::Prompt { secret, text });
            let answer = self.answers.borrow_mut().pop_front()?;
            Some(Secret::from(answer.as_bytes().to_vec()))
        }
    }

    /// Read one request off greetd's end, as JSON.
    fn read_request(s: &mut UnixStream) -> serde_json::Value {
        let mut len = [0u8; 4];
        s.read_exact(&mut len).unwrap();
        let mut body = vec![0u8; u32::from_ne_bytes(len) as usize];
        s.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    fn write_reply(s: &mut UnixStream, reply: serde_json::Value) {
        let body = serde_json::to_vec(&reply).unwrap();
        s.write_all(&(body.len() as u32).to_ne_bytes()).unwrap();
        s.write_all(&body).unwrap();
    }

    fn login() -> Login {
        Login {
            user: "mecha".into(),
            command: "/usr/bin/mechanix-session".into(),
            env: vec!["XDG_SESSION_TYPE=wayland".into()],
        }
    }

    /// Run a login against a greetd that answers each request in turn
    /// with `replies`; returns the outcome, the requests greetd got, and
    /// what the greeter was told.
    fn exchange(
        answers: &[&'static str],
        replies: Vec<serde_json::Value>,
    ) -> (Outcome, Vec<serde_json::Value>, Vec<FromWorker>) {
        let (mut ours, mut theirs) = UnixStream::pair().unwrap();
        let greetd = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for reply in replies {
                requests.push(read_request(&mut theirs));
                write_reply(&mut theirs, reply);
            }
            requests
        });
        let script = Script {
            answers: RefCell::new(answers.iter().copied().collect()),
            ..Script::default()
        };
        let outcome = run(&mut ours, &login(), &script);
        drop(ours);
        let requests = greetd.join().unwrap();
        (outcome, requests, script.told.into_inner())
    }

    fn ok() -> serde_json::Value {
        serde_json::json!({"type": "success"})
    }

    fn asks(kind: &str, text: &str) -> serde_json::Value {
        serde_json::json!({"type": "auth_message", "auth_message_type": kind, "auth_message": text})
    }

    fn error(kind: &str, text: &str) -> serde_json::Value {
        serde_json::json!({"type": "error", "error_type": kind, "description": text})
    }

    #[test]
    fn a_right_password_starts_the_session() {
        let (outcome, requests, told) = exchange(
            &["hunter2"],
            vec![ok(), asks("secret", "Password: "), ok(), ok()],
        );
        assert_eq!(outcome, Outcome::Success);
        assert_eq!(
            requests,
            vec![
                serde_json::json!({"type": "cancel_session"}),
                serde_json::json!({"type": "create_session", "username": "mecha"}),
                serde_json::json!({"type": "post_auth_message_response", "response": "hunter2"}),
                serde_json::json!({
                    "type": "start_session",
                    "cmd": ["/usr/bin/mechanix-session"],
                    "env": ["XDG_SESSION_TYPE=wayland"],
                }),
            ]
        );
        assert_eq!(
            told,
            vec![FromWorker::Prompt {
                secret: true,
                text: "Password: ".into()
            }]
        );
    }

    #[test]
    fn a_wrong_password_fails_without_starting_anything() {
        let (outcome, requests, _) = exchange(
            &["wrong"],
            vec![
                ok(),
                asks("secret", "Password: "),
                error("auth_error", "pam_authenticate: AUTH_ERR"),
            ],
        );
        assert_eq!(outcome, Outcome::Failed);
        assert_eq!(requests.len(), 3);
        assert!(requests.iter().all(|r| r["type"] != "start_session"));
    }

    /// Info and error text is passed on, and answered with nothing, as
    /// greetd needs every message answered.
    #[test]
    fn notes_are_passed_on_and_answered_with_nothing() {
        let (outcome, requests, told) = exchange(
            &["hunter2"],
            vec![
                ok(),
                asks("info", "Your password expires soon"),
                asks("secret", "Password: "),
                ok(),
                ok(),
            ],
        );
        assert_eq!(outcome, Outcome::Success);
        assert_eq!(requests[2]["response"], serde_json::Value::Null);
        assert_eq!(
            told[0],
            FromWorker::Info("Your password expires soon".into())
        );
    }

    #[test]
    fn a_greetd_error_is_shown() {
        let (outcome, _, told) = exchange(
            &[],
            vec![ok(), error("error", "a session is already scheduled")],
        );
        assert_eq!(outcome, Outcome::Error);
        assert_eq!(
            told,
            vec![FromWorker::Error("a session is already scheduled".into())]
        );
    }

    #[test]
    fn a_session_that_cannot_start_is_an_error() {
        let (outcome, _, told) = exchange(
            &["hunter2"],
            vec![
                ok(),
                asks("secret", "Password: "),
                ok(),
                error("error", "no such command"),
            ],
        );
        assert_eq!(outcome, Outcome::Error);
        assert_eq!(
            told.last(),
            Some(&FromWorker::Error("no such command".into()))
        );
    }

    /// The greeter went away mid-question: greetd's login is cancelled,
    /// not left waiting.
    #[test]
    fn a_greeter_gone_cancels_the_login() {
        let (outcome, requests, _) = exchange(&[], vec![ok(), asks("secret", "Password: "), ok()]);
        assert_eq!(outcome, Outcome::Error);
        assert_eq!(requests[2], serde_json::json!({"type": "cancel_session"}));
    }

    /// An answer JSON must escape goes through whole.
    #[test]
    fn answers_are_escaped() {
        let (_, requests, _) = exchange(
            &["a\"b\\c"],
            vec![ok(), asks("secret", "Password: "), ok(), ok()],
        );
        assert_eq!(requests[2]["response"], "a\"b\\c");
    }

    #[test]
    fn a_login_survives_the_arguments() {
        assert_eq!(
            Login::from_args(login().to_args().into_iter()),
            Some(login())
        );
        assert_eq!(Login::from_args(std::iter::once("mecha".into())), None);
    }
}
