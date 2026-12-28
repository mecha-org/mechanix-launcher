//! Tells when the installed apps may have changed: an inotify watch on
//! every directory holding entries, and on each data dir still without
//! `applications`, for one appearing, read on the ring.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::time::Duration;

use mecha_wayland::prelude::*;
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};

/// How long after the last change the rescan waits: installing an app
/// writes several files.
const SETTLE: Duration = Duration::from_secs(1);

/// The buffer for one inotify read.
const BUFFER: usize = 4096;

/// `IN_Q_OVERFLOW`: events were lost.
const Q_OVERFLOW: u32 = 0x4000;

/// `IN_IGNORED`: a watch went (removed, or its directory did).
const IGNORED: u32 = 0x8000;

pub(crate) struct Watch {
    fd: Option<OwnedFd>,
    /// The watches on data dirs without `applications`, for one appearing:
    /// only that name counts in them. A data dir with `applications` isn't
    /// watched; that directory's own watch tells when it goes.
    data_dir_watches: HashMap<PathBuf, i32>,
    reading: Option<Token>,
    buf: Vec<u8>,
    /// The pending wait before a rescan.
    settling: Option<Token>,
}

impl Watch {
    /// A watch on `data_dirs` and the `entry_dirs` under them; without
    /// inotify, a watch that never wakes.
    pub(crate) fn new(data_dirs: &[PathBuf], entry_dirs: &[PathBuf]) -> Watch {
        let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)
            .inspect_err(|e| tracing::warn!("apps: no inotify, installs show after a restart: {e}"))
            .ok();
        let mut watch = Watch {
            fd,
            data_dir_watches: HashMap::new(),
            reading: None,
            buf: vec![0; BUFFER],
            settling: None,
        };
        watch.add(data_dirs, entry_dirs);
        watch
    }

    /// Watch every directory entries are looked for in (as a scan found
    /// them), and each data dir still without `applications`. Run again
    /// after a rescan, for directories that appeared or went; watching a
    /// directory twice is the same watch.
    pub(crate) fn add(&mut self, data_dirs: &[PathBuf], entry_dirs: &[PathBuf]) {
        let Some(fd) = &self.fd else {
            return;
        };
        let moves =
            WatchFlags::CREATE | WatchFlags::DELETE | WatchFlags::MOVED_FROM | WatchFlags::MOVED_TO;
        for dir in data_dirs {
            if dir.join("applications").is_dir() {
                if let Some(wd) = self.data_dir_watches.remove(dir) {
                    let _ = inotify::remove_watch(fd, wd);
                }
            } else if !self.data_dir_watches.contains_key(dir)
                && let Ok(wd) = inotify::add_watch(fd, dir, moves | WatchFlags::ONLYDIR)
            {
                self.data_dir_watches.insert(dir.clone(), wd);
            }
        }
        let entries =
            moves | WatchFlags::CLOSE_WRITE | WatchFlags::DELETE_SELF | WatchFlags::MOVE_SELF;
        for dir in entry_dirs {
            if let Err(e) = inotify::add_watch(fd, dir, entries | WatchFlags::ONLYDIR) {
                tracing::debug!("apps: can't watch {}: {e}", dir.display());
            }
        }
    }

    /// Keep a read armed.
    pub(crate) fn arm(&mut self, ring: &mut Ring) {
        if self.reading.is_none()
            && let Some(fd) = &self.fd
        {
            let buf = std::mem::take(&mut self.buf);
            self.reading = Some(ring.read(fd.as_fd(), buf));
        }
    }

    /// Handle a completion; whether the directories settled after a
    /// change, for a rescan.
    pub(crate) fn complete(&mut self, ring: &mut Ring, e: &IoEvent) -> bool {
        if self.settling == Some(e.token) {
            self.settling = None;
            ring.finish(e.token);
            return true;
        }
        if self.reading != Some(e.token) {
            return false;
        }
        self.reading = None;
        let done = ring
            .finish(e.token)
            .expect("apps: a completed read is finishable");
        if e.result > 0 {
            let len = e.result as usize;
            let data_dirs: Vec<i32> = self.data_dir_watches.values().copied().collect();
            if changed(&done.buf[..len.min(done.buf.len())], &data_dirs) && self.settling.is_none()
            {
                self.settling = Some(ring.timeout(SETTLE));
            }
        } else {
            let error = if e.result < 0 {
                io::Error::from_raw_os_error(-e.result)
            } else {
                io::Error::from(io::ErrorKind::UnexpectedEof)
            };
            // An interrupted read is armed again on the next turn. Any other
            // failure stops the reads, or they would complete forever.
            if error.kind() != io::ErrorKind::Interrupted {
                tracing::warn!("apps: inotify read failed, installs show after a restart: {error}");
                self.fd = None;
            }
        }
        self.buf = done.buf;
        false
    }
}

/// Whether the inotify events in `buf` touch the installed apps: anything
/// in a directory of entries, an `applications` coming or going in a data
/// dir, or lost events. A watch going says nothing itself.
fn changed(buf: &[u8], data_dir_watches: &[i32]) -> bool {
    // struct inotify_event { int wd; u32 mask; u32 cookie; u32 len; char name[len]; }
    const HEADER: usize = 16;
    let mut rest = buf;
    while rest.len() >= HEADER {
        let word = |at: usize| u32::from_ne_bytes(rest[at..at + 4].try_into().unwrap());
        let (wd, mask, len) = (word(0) as i32, word(4), word(12) as usize);
        let name = rest.get(HEADER..HEADER + len).unwrap_or_default();
        let name = name.split(|&b| b == 0).next().unwrap_or_default();
        let ours = mask & IGNORED == 0;
        if mask & Q_OVERFLOW != 0
            || ours && (!data_dir_watches.contains(&wd) || name == b"applications")
        {
            return true;
        }
        rest = rest.get(HEADER + len..).unwrap_or_default();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(wd: i32, mask: u32, name: &str) -> Vec<u8> {
        let mut name = name.as_bytes().to_vec();
        name.resize(name.len().div_ceil(16).max(1) * 16, 0);
        let mut out = Vec::new();
        out.extend(wd.to_ne_bytes());
        out.extend(mask.to_ne_bytes());
        out.extend(0u32.to_ne_bytes());
        out.extend((name.len() as u32).to_ne_bytes());
        out.extend(name);
        out
    }

    #[test]
    fn only_applications_counts_in_a_data_dir() {
        let data = [1];
        assert!(!changed(&event(1, 0x100, "recently-used.xbel"), &data));
        assert!(changed(&event(1, 0x100, "applications"), &data));
        assert!(changed(&event(2, 0x8, "foo.desktop"), &data));
        assert!(changed(&event(-1, Q_OVERFLOW, ""), &data));
        let both = [event(1, 0x100, "cache"), event(2, 0x200, "x.desktop")].concat();
        assert!(changed(&both, &data));
        assert!(!changed(&[], &data));
        // A watch removed (a data dir's, once `applications` appeared).
        assert!(!changed(&event(1, IGNORED, ""), &data));
        assert!(!changed(&event(2, IGNORED, ""), &data));
    }
}
