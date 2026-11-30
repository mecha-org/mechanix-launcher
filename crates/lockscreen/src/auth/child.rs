//! A child process on the ring: its exit polled through a pidfd, and the
//! process reaped once it exited. What it reads or writes is its owner's.

use std::io;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::process::Command;

use mecha_wayland::prelude::*;

pub(super) struct Child {
    process: std::process::Child,
    /// Kept open while its poll may be in flight.
    _pidfd: OwnedFd,
    /// The pidfd poll in flight, until the child exits.
    exiting: Option<Token>,
}

impl Child {
    /// Spawn `command` and poll for its exit. One whose pidfd can't be
    /// opened is killed and reaped.
    pub(super) fn spawn(command: &mut Command, ring: &mut Ring) -> io::Result<Child> {
        let mut process = command.spawn()?;
        // Our unreaped child: its pid can't be reused yet.
        let pidfd = match pidfd_open(process.id()) {
            Ok(fd) => fd,
            Err(e) => {
                let _ = process.kill();
                let _ = process.wait();
                return Err(e);
            }
        };
        let exiting = ring.poll(pidfd.as_fd(), libc::POLLIN as u32);
        Ok(Child {
            process,
            _pidfd: pidfd,
            exiting: Some(exiting),
        })
    }

    /// `token` is its exit's.
    pub(super) fn exits_with(&self, token: Token) -> bool {
        self.exiting == Some(token)
    }

    /// Whether `token` is its exit: if so, it is reaped.
    pub(super) fn exited(&mut self, token: Token, ring: &mut Ring) -> bool {
        if !self.exits_with(token) {
            return false;
        }
        self.exiting = None;
        ring.finish(token);
        let _ = self.process.try_wait();
        true
    }

    /// Its exit hasn't been seen yet.
    pub(super) fn running(&self) -> bool {
        self.exiting.is_some()
    }

    pub(super) fn kill(&mut self) {
        let _ = self.process.kill();
    }
}

fn pidfd_open(pid: u32) -> io::Result<OwnedFd> {
    let pid = libc::pid_t::try_from(pid).map_err(io::Error::other)?;
    // SAFETY: a plain syscall; a non-negative result is a new fd we own.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    let Ok(fd) = i32::try_from(fd) else {
        return Err(io::Error::other("pidfd_open: fd out of range"));
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: as above.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}
