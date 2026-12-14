//! Unlock methods, each its own PAM service, run in worker processes (see
//! [`worker`]): one at a time a method.
//!
//! - [`start`] spawns `/proc/self/exe --auth-worker <service>` with one
//!   end of a `SOCK_SEQPACKET` socketpair as its stdin. The other end has a
//!   `recvmsg` kept waiting on the ring, and the worker's exit is polled
//!   (see [`Child`]). Nothing else waits on anything.
//! - Each packet a worker sends is an [`AuthEvent`], with its method.
//!   [`answer`] sends a method the answer to its last prompt. [`cancel`]
//!   kills its worker.
//! - A worker is gone once its socket read has ended, its exit was seen
//!   and its answers' buffers came back. Until then its buffers are the
//!   ring's and its fds stay open.
//!
//! As greetd's greeter ([`Backend::Greetd`]), the worker is
//! `--greetd-worker` instead: greetd runs the login, and the worker relays
//! it the same way (see [`greetd`]).

mod child;
pub mod greetd;
pub mod wire;
pub mod worker;

use std::os::fd::{AsFd, OwnedFd};
use std::process::{Command, Stdio};

use mecha_wayland::prelude::*;
use rustix::net::{AddressFamily, SocketFlags, SocketType, socketpair};
use zeroize::Zeroize;

pub use wire::{FromWorker, Outcome};

use self::child::Child;

/// The argument that makes the launcher binary an auth worker.
pub const WORKER_ARG: &str = "--auth-worker";

/// The argument that makes the greeter binary greetd's auth worker,
/// followed by [`greetd::Login::to_args`].
pub const GREETD_WORKER_ARG: &str = "--greetd-worker";

/// Who runs the conversation a worker relays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Backend {
    /// PAM, in the worker, for the session's own user: the lock screen.
    Pam,
    /// greetd, for logging in: the greeter.
    Greetd(greetd::Login),
}
impl Resource for Backend {}

/// A way to unlock, each with its own PAM service file in `/etc/pam.d`
/// (the crate's `resources/pam.d`). Both are typed, into the one input, so
/// one runs at a time and the user switches between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    /// A numeric PIN: `pam_mxpin`, which the `mxpin` tool checks and
    /// counts the tries for (see the `mxpin` crate).
    Pin,
    /// The account password, through the distro's shared auth stack.
    Password,
}

impl Method {
    /// Every method.
    pub const ALL: [Method; 2] = [Method::Pin, Method::Password];

    /// The PAM service: the lock screen's, for this method.
    pub fn service(self) -> &'static str {
        match self {
            Method::Pin => "mechanix-lock-pin",
            Method::Password => "mechanix-lock-password",
        }
    }
}

/// One message from a method's current worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthEvent {
    pub method: Method,
    pub message: FromWorker,
}
impl Signal for AuthEvent {}

struct Worker {
    method: Method,
    child: Child,
    sock: OwnedFd,
    /// The socket read in flight, until the worker hangs up.
    reading: Option<Token>,
    /// Answers in flight: their buffers come back to be wiped.
    sending: Vec<Token>,
    /// Over: cancelled, or its outcome reported. Nothing more it says
    /// counts; it stays only until the ring hands back its buffers.
    over: bool,
}

impl Worker {
    fn holds(&self, token: Token) -> bool {
        self.reading == Some(token) || self.sending.contains(&token)
    }

    fn gone(&self) -> bool {
        self.reading.is_none() && !self.child.running() && self.sending.is_empty()
    }
}

/// Every worker not yet gone. At most one a method is not over: its
/// current one.
#[derive(Default)]
pub(crate) struct Auth {
    workers: Vec<Worker>,
}
impl Resource for Auth {}

impl Auth {
    fn current(&mut self, method: Method) -> Option<&mut Worker> {
        self.workers
            .iter_mut()
            .find(|w| w.method == method && !w.over)
    }
}

pub(crate) fn install(app: &mut App, backend: Backend) {
    app.insert_resource(backend);
    app.init_resource::<Auth>().system(on_io);
}

fn seqpacket_pair() -> std::io::Result<(OwnedFd, OwnedFd)> {
    Ok(socketpair(
        AddressFamily::UNIX,
        SocketType::SEQPACKET,
        SocketFlags::CLOEXEC,
        None,
    )?)
}

/// Start `method`, ending its current worker. False if the worker could
/// not be spawned.
pub(crate) fn start(app: &mut App, method: Method) -> bool {
    cancel(app, method);
    let mut command = Command::new("/proc/self/exe");
    match app.resource::<Backend>() {
        Backend::Pam => command.arg(WORKER_ARG).arg(method.service()),
        // greetd's own stack: one login, whatever the method.
        Backend::Greetd(login) => command.arg(GREETD_WORKER_ARG).args(login.to_args()),
    };
    let spawned = seqpacket_pair().and_then(|(ours, theirs)| {
        command.stdin(Stdio::from(theirs)).stdout(Stdio::null());
        let child = Child::spawn(&mut command, &mut app.resource_mut::<Ring>())?;
        Ok((ours, child))
    });
    let (sock, child) = match spawned {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("starting the auth worker: {e}");
            return false;
        }
    };
    let reading =
        app.resource_mut::<Ring>()
            .recvmsg(sock.as_fd(), Vec::with_capacity(wire::MAX_PACKET), 0);
    app.resource_mut::<Auth>().workers.push(Worker {
        method,
        child,
        sock,
        reading: Some(reading),
        sending: Vec::new(),
        over: false,
    });
    true
}

/// Answer the last prompt of `method`'s current worker.
pub(crate) fn answer(app: &mut App, method: Method, text: &[u8]) {
    let packet = wire::encode_answer(text);
    let (mut auth, mut ring) = app.query::<(ResMut<Auth>, ResMut<Ring>)>();
    let Some(w) = auth.current(method) else {
        return;
    };
    let token = ring.sendmsg(w.sock.as_fd(), packet, Vec::new());
    w.sending.push(token);
}

/// End `method`'s current worker, if any: it is killed, and nothing it
/// says is reported.
pub(crate) fn cancel(app: &mut App, method: Method) {
    if let Some(w) = app.resource_mut::<Auth>().current(method) {
        w.over = true;
        w.child.kill();
    }
}

/// End every current worker.
pub(crate) fn cancel_all(app: &mut App) {
    for m in Method::ALL {
        cancel(app, m);
    }
}

fn on_io(app: &mut App, e: &IoEvent) {
    let mut reports = Vec::new();
    {
        let (mut auth, mut ring) = app.query::<(ResMut<Auth>, ResMut<Ring>)>();
        let Some(w) = auth
            .workers
            .iter_mut()
            .find(|w| w.holds(e.token) || w.child.exits_with(e.token))
        else {
            return;
        };
        if w.child.exited(e.token, &mut ring) {
            // Reaped; its read ends on its own.
        } else if w.reading == Some(e.token) {
            w.reading = None;
            let mut buf = ring.finish(e.token).map(|c| c.buf).unwrap_or_default();
            let message = (e.result > 0)
                .then(|| FromWorker::decode(&buf))
                .flatten()
                // Hung up without a verdict: it crashed, or was killed.
                .or_else(|| (e.result <= 0).then_some(FromWorker::Done(Outcome::Error)));
            let finished = matches!(message, Some(FromWorker::Done(_)));
            if let Some(m) = message
                && !w.over
            {
                reports.push((w.method, m));
            }
            w.over |= finished;
            if !finished {
                buf.clear();
                w.reading = Some(ring.recvmsg(w.sock.as_fd(), buf, 0));
            }
        } else {
            w.sending.retain(|t| *t != e.token);
            if let Some(mut c) = ring.finish(e.token) {
                c.buf.zeroize();
            }
        }
        auth.workers.retain(|w| !w.gone());
    }
    for (method, message) in reports {
        app.signal(AuthEvent { method, message });
    }
}
