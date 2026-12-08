//! A user's failed tries and any wait: what `<uid>.attempts` holds.

use std::time::Duration;

use mxpin::{ATTEMPTS, Status};

/// The first wait, and the one the waits double from.
const BASE_MS: u64 = 30 * 1000;
/// The longest wait.
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// The wait after the `fails`th wrong try in a row, from the
/// [`ATTEMPTS`]th on: 30 s after each of 19 tries, then doubling every 10
/// tries, to 8.5 h; a day after that.
fn wait_ms(fails: u32) -> u64 {
    let Some(n) = fails.checked_sub(ATTEMPTS) else {
        return 0;
    };
    match n {
        0..19 => BASE_MS,
        19..129 => BASE_MS << ((n - 19) / 10),
        _ => DAY_MS,
    }
}

/// When it is: `CLOCK_BOOTTIME`, which the wall clock doesn't move, and
/// the boot it counts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Now {
    pub boot: String,
    pub ms: u64,
}

/// A wait running: until `until_ms` in boot `boot`. Its length follows
/// from the wrong tries, so it isn't kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wait {
    pub boot: String,
    pub until_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attempts {
    /// Wrong tries in a row, since the last right PIN.
    pub fails: u32,
    pub wait: Option<Wait>,
}

impl Attempts {
    /// Bring the state up to `now`: a wait from another boot restarts in
    /// this one, whole, and a wait that has run out ends. True if
    /// anything changed, to be saved.
    pub fn catch_up(&mut self, now: &Now) -> bool {
        let len_ms = wait_ms(self.fails);
        let Some(w) = &mut self.wait else {
            return false;
        };
        if w.boot != now.boot {
            w.boot.clone_from(&now.boot);
            w.until_ms = now.ms.saturating_add(len_ms);
            return true;
        }
        if now.ms >= w.until_ms {
            self.wait = None;
            return true;
        }
        false
    }

    /// What is left of the wait at `now`.
    pub fn remaining(&self, now: &Now) -> Duration {
        self.wait
            .as_ref()
            .filter(|w| w.boot == now.boot)
            .map_or(Duration::ZERO, |w| {
                Duration::from_millis(w.until_ms.saturating_sub(now.ms))
            })
    }

    /// One more wrong try, and its wait, if it has one.
    pub fn fail(&mut self, now: &Now) {
        self.fails = self.fails.saturating_add(1);
        let len_ms = wait_ms(self.fails);
        if len_ms > 0 {
            self.wait = Some(Wait {
                boot: now.boot.clone(),
                until_ms: now.ms.saturating_add(len_ms),
            });
        }
    }

    /// The status at `now`, caught up, for a PIN of `digits` digits: 0 for
    /// none set.
    pub fn status(&self, digits: u8, now: &Now) -> Status {
        let wait = self.remaining(now);
        Status {
            digits,
            attempts_left: if wait.is_zero() {
                ATTEMPTS.saturating_sub(self.fails).max(1)
            } else {
                0
            },
            wait,
        }
    }

    pub fn encode(&self) -> String {
        let mut out = format!("fails={}\n", self.fails);
        if let Some(w) = &self.wait {
            out += &format!("boot={}\nuntil_ms={}\n", w.boot, w.until_ms);
        }
        out
    }

    /// What `encode` wrote. Anything else is `None`: the caller treats a
    /// file it can't read as broken, never as no failures.
    pub fn decode(text: &str) -> Option<Attempts> {
        let mut a = Attempts::default();
        let (mut boot, mut until_ms) = (None, None);
        for line in text.lines() {
            let (key, value) = line.split_once('=')?;
            match key {
                "fails" => a.fails = value.parse().ok()?,
                "boot" => boot = Some(value.to_owned()),
                "until_ms" => until_ms = Some(value.parse().ok()?),
                _ => return None,
            }
        }
        a.wait = match (boot, until_ms) {
            (Some(boot), Some(until_ms)) => Some(Wait { boot, until_ms }),
            (None, None) => None,
            _ => return None,
        };
        Some(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(boot: &str, s: u64) -> Now {
        Now {
            boot: boot.into(),
            ms: s * 1000,
        }
    }

    #[test]
    fn the_third_wrong_try_starts_a_wait() {
        let mut a = Attempts::default();
        let now = at("a", 100);
        assert_eq!(a.status(4, &now).attempts_left, 3);
        a.fail(&now);
        assert_eq!(a.status(4, &now).attempts_left, 2);
        a.fail(&now);
        assert_eq!(a.status(4, &now).attempts_left, 1);
        a.fail(&now);
        let s = a.status(4, &now);
        assert_eq!((s.attempts_left, s.wait), (0, Duration::from_secs(30)));
        assert!(s.waiting());
    }

    #[test]
    fn the_status_carries_the_length() {
        let a = Attempts::default();
        let now = at("a", 0);
        assert_eq!(a.status(6, &now).digits, 6);
        assert!(!a.status(0, &now).set());
    }

    #[test]
    fn after_a_wait_each_wrong_try_waits() {
        let mut a = Attempts::default();
        for _ in 0..3 {
            a.fail(&at("a", 0));
        }
        assert!(!a.catch_up(&at("a", 29)));
        assert_eq!(a.remaining(&at("a", 29)), Duration::from_secs(1));
        assert!(a.catch_up(&at("a", 30)));
        let s = a.status(4, &at("a", 30));
        assert_eq!((s.attempts_left, s.wait), (1, Duration::ZERO));
        a.fail(&at("a", 30));
        assert_eq!(a.remaining(&at("a", 30)), Duration::from_secs(30));
    }

    #[test]
    fn waits_start_at_the_third_try_then_double() {
        let s = |n| Duration::from_millis(wait_ms(n)).as_secs();
        assert_eq!([s(1), s(2)], [0, 0]);
        assert_eq!([s(3), s(21)], [30, 30]);
        assert_eq!([s(22), s(31), s(32), s(41)], [30, 30, 60, 60]);
        assert_eq!(s(131), 30 << 10);
        assert_eq!([s(132), s(500), s(u32::MAX)], [86_400; 3]);
    }

    #[test]
    fn a_reboot_restarts_the_wait() {
        let mut a = Attempts::default();
        for _ in 0..3 {
            a.fail(&at("a", 500));
        }
        // Rebooted 50 s in: a new boot's clock starts low.
        let after = at("b", 5);
        assert_eq!(a.remaining(&after), Duration::ZERO, "not yet caught up");
        assert!(a.catch_up(&after));
        assert_eq!(a.remaining(&after), Duration::from_secs(30));
        assert_eq!(a.status(4, &after).attempts_left, 0);
    }

    #[test]
    fn a_reboot_restarts_a_later_wait_at_its_length() {
        let mut a = Attempts::default();
        for _ in 0..32 {
            a.fail(&at("a", 0));
        }
        assert!(a.catch_up(&at("b", 5)));
        assert_eq!(a.remaining(&at("b", 5)), Duration::from_secs(60));
    }

    #[test]
    fn the_count_survives_a_reboot() {
        let mut a = Attempts::default();
        a.fail(&at("a", 1));
        a.fail(&at("a", 2));
        let saved = Attempts::decode(&a.encode()).unwrap();
        assert!(!a.clone().catch_up(&at("b", 1)));
        assert_eq!(saved.status(4, &at("b", 1)).attempts_left, 1);
    }

    #[test]
    fn encoding_round_trips() {
        let mut a = Attempts::default();
        assert_eq!(Attempts::decode(&a.encode()), Some(a.clone()));
        for _ in 0..4 {
            a.fail(&at("4f1c", 7));
        }
        assert_eq!(Attempts::decode(&a.encode()), Some(a));
    }

    #[test]
    fn a_damaged_file_does_not_decode() {
        for text in [
            "fails=x\n",
            "fails=1\nrounds=0\nboot=a\n",
            "fails=1\nwhat=2\n",
            "fails\n",
        ] {
            assert_eq!(Attempts::decode(text), None, "{text:?}");
        }
    }
}
