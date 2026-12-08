//! One user's files, `<uid>.hash` and `<uid>.attempts`, in the state
//! directory: read and written only while that user's lock, `<uid>.lock`,
//! is held, each replaced whole and durably.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::attempts::Attempts;

/// The state directory, 0700 `mxpin`.
pub const DIR: &str = "/var/lib/mechanix/mxpin";

/// The largest file read: a hash or an attempts record is far smaller.
const MAX_FILE: u64 = 4096;

/// How long a command waits for the user's lock before it gives up. A
/// command holds it for one check at most, well under this.
const LOCK_WAIT: Duration = Duration::from_secs(2);
/// How often the lock is tried again meanwhile.
const LOCK_RETRY: Duration = Duration::from_millis(20);

/// The PIN as kept: its hash, and how many digits it has, for the PIN pad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    /// The Argon2id PHC string.
    pub phc: String,
    /// 4 or 6.
    pub digits: u8,
}

impl Pin {
    /// The hash on its own line, then `digits=4` or `digits=6`.
    fn encode(&self) -> String {
        format!("{}\ndigits={}\n", self.phc, self.digits)
    }

    /// What `encode` wrote; `None` for anything else: a file that doesn't
    /// read is broken, never no PIN.
    fn decode(text: &str) -> Option<Pin> {
        let mut lines = text.lines();
        let phc = lines.next().filter(|l| !l.is_empty())?.to_owned();
        let digits = match lines.next()? {
            "digits=4" => 4,
            "digits=6" => 6,
            _ => return None,
        };
        if lines.next().is_some() {
            return None;
        }
        Some(Pin { phc, digits })
    }
}

/// One user's files, that user's lock held. Every command for the user
/// takes it, so one runs at a time: parallel tries don't get a check each
/// for one count. Other users' commands don't wait on it.
pub struct Store {
    dir: PathBuf,
    uid: u32,
    _lock: File,
}

fn open(path: &Path, opts: &mut OpenOptions) -> io::Result<File> {
    opts.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .mode(0o600)
        .open(path)
}

impl Store {
    /// Take the user's lock, waiting [`LOCK_WAIT`] at most: a command
    /// stuck while holding it fails the others, rather than hanging them.
    pub fn lock(dir: &Path, uid: u32) -> io::Result<Store> {
        Self::lock_within(dir, uid, LOCK_WAIT)
    }

    fn lock_within(dir: &Path, uid: u32, wait: Duration) -> io::Result<Store> {
        let lock = open(
            &dir.join(format!("{uid}.lock")),
            OpenOptions::new().read(true).write(true).create(true),
        )?;
        let deadline = Instant::now() + wait;
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(e)) => return Err(e),
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "another command holds the PIN's lock",
                ));
            }
            std::thread::sleep(LOCK_RETRY);
        }
        Ok(Store {
            dir: dir.to_owned(),
            uid,
            _lock: lock,
        })
    }

    fn path(&self, ext: &str) -> PathBuf {
        self.dir.join(format!("{}.{ext}", self.uid))
    }

    fn read(&self, ext: &str) -> io::Result<Option<String>> {
        let f = match open(&self.path(ext), OpenOptions::new().read(true)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            f => f?,
        };
        let mut text = String::new();
        f.take(MAX_FILE).read_to_string(&mut text)?;
        Ok(Some(text))
    }

    /// Replace a file whole: written and synced beside it, renamed over
    /// it, and the directory synced, so the rename lasts.
    fn write(&self, ext: &str, text: &str) -> io::Result<()> {
        let tmp = self.path(&format!("{ext}.tmp"));
        let mut f = open(
            &tmp,
            OpenOptions::new().write(true).create(true).truncate(true),
        )?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, self.path(ext))?;
        self.sync_dir()
    }

    fn remove(&self, ext: &str) -> io::Result<()> {
        match std::fs::remove_file(self.path(ext)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => self.sync_dir(),
        }
    }

    fn sync_dir(&self) -> io::Result<()> {
        File::open(&self.dir)?.sync_all()
    }

    /// The PIN, if one is set. A file that doesn't read is an error.
    pub fn pin(&self) -> io::Result<Option<Pin>> {
        self.read("hash")?
            .map(|text| {
                Pin::decode(&text).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "hash"))
            })
            .transpose()
    }

    /// Set the PIN; its attempts start over.
    pub fn set_pin(&self, pin: &Pin) -> io::Result<()> {
        self.write("hash", &pin.encode())?;
        self.remove("attempts")
    }

    /// Forget the PIN and its attempts.
    pub fn clear(&self) -> io::Result<()> {
        self.remove("hash")?;
        self.remove("attempts")
    }

    /// The attempts; none recorded is none made. A file that doesn't read
    /// is an error, never a fresh start.
    pub fn attempts(&self) -> io::Result<Attempts> {
        match self.read("attempts")? {
            None => Ok(Attempts::default()),
            Some(text) => Attempts::decode(&text)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "attempts")),
        }
    }

    /// Save the attempts; none made is no file.
    pub fn save_attempts(&self, a: &Attempts) -> io::Result<()> {
        if *a == Attempts::default() {
            self.remove("attempts")
        } else {
            self.write("attempts", &a.encode())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attempts::Now;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mxpin-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn store(name: &str) -> Store {
        Store::lock(&dir(name), 1000).unwrap()
    }

    fn pin(phc: &str, digits: u8) -> Pin {
        Pin {
            phc: phc.into(),
            digits,
        }
    }

    #[test]
    fn attempts_persist_and_clear() {
        let s = store("persist");
        assert_eq!(s.attempts().unwrap(), Attempts::default());
        let mut a = Attempts::default();
        a.fail(&Now {
            boot: "b".into(),
            ms: 1,
        });
        s.save_attempts(&a).unwrap();
        assert_eq!(s.attempts().unwrap(), a);
        s.save_attempts(&Attempts::default()).unwrap();
        assert!(!s.path("attempts").exists());
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn a_damaged_record_is_an_error() {
        let s = store("damaged");
        std::fs::write(s.path("attempts"), "fails=lots\n").unwrap();
        assert!(s.attempts().is_err());
        for text in ["$argon2id$x\ndigits=5\n", "$argon2id$x\n"] {
            std::fs::write(s.path("hash"), text).unwrap();
            assert!(s.pin().is_err(), "{text:?}");
        }
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn the_pin_sets_and_clears() {
        let s = store("pin");
        assert_eq!(s.pin().unwrap(), None);
        s.set_pin(&pin("$argon2id$x", 6)).unwrap();
        assert_eq!(s.pin().unwrap(), Some(pin("$argon2id$x", 6)));
        s.clear().unwrap();
        assert_eq!(s.pin().unwrap(), None);
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn a_held_lock_fails_the_next_command_soon() {
        let dir = dir("lock");
        let held = Store::lock(&dir, 1000).unwrap();
        let wait = Duration::from_millis(100);
        let start = Instant::now();
        let e = Store::lock_within(&dir, 1000, wait).err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
        assert!(start.elapsed() >= wait && start.elapsed() < Duration::from_secs(1));
        // Another user's commands don't wait on it.
        Store::lock_within(&dir, 1001, Duration::ZERO).unwrap();
        drop(held);
        Store::lock_within(&dir, 1000, Duration::ZERO).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
