//! greetd's greeter: who logs in, and into which session.
//!
//! greetd itself only takes a name to log in and a command to start: it
//! lists neither accounts nor sessions and remembers nothing. The host
//! finds them (the system's login accounts, its `wayland-sessions`
//! entries) and hands them over in [`GreeterModule`]; this module keeps
//! the choice, exposes the lists to the view's picker sheets while there
//! is another to pick, and remembers the account that logged in last and
//! each account's last session in a small state file, read back at the
//! next start.
//!
//! Changing either starts the login afresh with greetd, unless an answer
//! is being checked.

use std::collections::BTreeMap;
use std::path::PathBuf;

use mecha_wayland::prelude::*;

use crate::auth::{Backend, greetd::Login};
use crate::{LockSettings, Method};

/// A session to log in to: a `wayland-sessions` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// The entry's id, its file name without `.desktop`: what is
    /// remembered.
    pub id: String,
    /// Its name, as shown.
    pub name: String,
    /// The command line, as a shell reads it.
    pub command: String,
    /// `NAME=value` pairs for it, set before PAM opens the session, so
    /// they reach `pam_systemd` (`XDG_SESSION_TYPE`, …).
    pub env: Vec<String>,
}

/// The lock screen as greetd's greeter: the same screen, locked from the
/// start, asking for the password through greetd (see `auth::greetd`).
/// Its run ends once the login succeeds and greetd has the session to
/// start, or with a failure if the compositor ends the lock. logind's
/// `Unlock` doesn't open it. Installs as
/// [`LockscreenModule`](crate::LockscreenModule) does; the host calls
/// [`run_worker_if_asked`](crate::run_worker_if_asked) first thing in
/// `main` the same way.
///
/// Only the password: greetd's PAM stack is the system's login, and a
/// PIN can't unlock what the password guards (the keyring) at the first
/// login after boot.
pub struct GreeterModule {
    /// The accounts to offer, the first the default. Not empty.
    pub accounts: Vec<String>,
    /// The sessions to offer, the first the default. Not empty.
    pub sessions: Vec<Session>,
    /// Where the last choices are kept; `None` keeps nothing.
    pub state: Option<PathBuf>,
}

impl Module for GreeterModule {
    fn install(self, app: &mut App) {
        let memory = self
            .state
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| Memory::parse(&text))
            .unwrap_or_default();
        let mut choices = Choices {
            accounts: self.accounts,
            sessions: self.sessions,
            account: 0,
            session: 0,
            memory,
            state: self.state,
        };
        choices.account = choices
            .memory
            .account
            .as_ref()
            .and_then(|a| choices.accounts.iter().position(|x| x == a))
            .unwrap_or(0);
        choices.pick_session();
        let login = choices.login();
        app.insert_resource(choices);
        let settings = LockSettings {
            enabled: true,
            methods: vec![Method::Password],
        };
        crate::install(app, Backend::Greetd(login), settings, true);
    }
}

/// What the greeter last logged in to, as the state file has it: a line
/// `account NAME`, and a line `session NAME ID` for each account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Memory {
    account: Option<String>,
    sessions: BTreeMap<String, String>,
}

impl Memory {
    fn parse(text: &str) -> Memory {
        let mut m = Memory::default();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("account ") {
                let name = rest.trim();
                if !name.is_empty() && !name.contains(char::is_whitespace) {
                    m.account = Some(name.into());
                }
            } else if let Some(rest) = line.strip_prefix("session ") {
                // The account name has no spaces; the session id may.
                if let Some((name, id)) = rest.split_once(' ') {
                    let (name, id) = (name.trim(), id.trim());
                    if !name.is_empty() && !id.is_empty() {
                        m.sessions.insert(name.into(), id.into());
                    }
                }
            }
        }
        m
    }

    fn text(&self) -> String {
        let mut text = String::new();
        if let Some(a) = &self.account {
            text += &format!("account {a}\n");
        }
        for (name, id) in &self.sessions {
            text += &format!("session {name} {id}\n");
        }
        text
    }
}

struct Choices {
    accounts: Vec<String>,
    sessions: Vec<Session>,
    account: usize,
    session: usize,
    memory: Memory,
    state: Option<PathBuf>,
}
impl Resource for Choices {}

/// Greeter choices offered in the view's picker sheets. Each list is
/// non-empty only while there is more than one choice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PickerChoices {
    pub accounts: Vec<String>,
    pub account: usize,
    /// The current account's name, even when it is the only one.
    pub account_name: String,
    /// `(id, display_name)` for each installed session.
    pub sessions: Vec<(String, String)>,
    pub session: usize,
}

impl Choices {
    /// The account's last session, else the default.
    fn pick_session(&mut self) {
        let account = &self.accounts[self.account];
        self.session = self
            .memory
            .sessions
            .get(account)
            .and_then(|id| self.sessions.iter().position(|s| &s.id == id))
            .unwrap_or(0);
    }

    fn login(&self) -> Login {
        let session = &self.sessions[self.session];
        Login {
            user: self.accounts[self.account].clone(),
            command: session.command.clone(),
            env: session.env.clone(),
        }
    }

    /// Pick account `index` (and its last remembered session). Returns
    /// `false` if out of range or already selected.
    fn select_account(&mut self, index: usize) -> bool {
        if index >= self.accounts.len() || index == self.account {
            return false;
        }
        self.account = index;
        self.pick_session();
        true
    }

    /// Pick session `index`. Returns `false` if out of range or already
    /// selected.
    fn select_session(&mut self, index: usize) -> bool {
        if index >= self.sessions.len() || index == self.session {
            return false;
        }
        self.session = index;
        true
    }

    /// The lists to offer in picker sheets: each only while there is
    /// another choice.
    fn picker_choices(&self) -> PickerChoices {
        PickerChoices {
            accounts: if self.accounts.len() > 1 {
                self.accounts.clone()
            } else {
                Vec::new()
            },
            account: self.account,
            account_name: self.accounts.get(self.account).cloned().unwrap_or_default(),
            sessions: if self.sessions.len() > 1 {
                self.sessions
                    .iter()
                    .map(|s| (s.id.clone(), s.name.clone()))
                    .collect()
            } else {
                Vec::new()
            },
            session: self.session,
        }
    }

    /// Note this login as the last, for the account and overall.
    fn logged_in(&mut self) {
        let account = self.accounts[self.account].clone();
        self.memory
            .sessions
            .insert(account.clone(), self.sessions[self.session].id.clone());
        self.memory.account = Some(account);
    }
}

/// The greeter's picker choices, for the view; empty outside the greeter.
pub(crate) fn choices(app: &App) -> PickerChoices {
    if !app.has_resource::<Choices>() {
        return PickerChoices::default();
    }
    app.resource::<Choices>().picker_choices()
}

/// Select account `index` and start the login afresh with it. Nothing while
/// an answer is being checked.
pub(crate) fn select_account(app: &mut App, index: usize) {
    apply_selection(app, |c| c.select_account(index));
}

/// Select session `index` and start the login afresh with it. Nothing while
/// an answer is being checked.
pub(crate) fn select_session(app: &mut App, index: usize) {
    apply_selection(app, |c| c.select_session(index));
}

fn apply_selection(app: &mut App, change: impl FnOnce(&mut Choices) -> bool) {
    if !app.has_resource::<Choices>() || crate::unlock::answering(app) {
        return;
    }
    let login = {
        let mut c = app.resource_mut::<Choices>();
        if !change(&mut c) {
            return;
        }
        c.login()
    };
    *app.resource_mut::<Backend>() = Backend::Greetd(login);
    crate::unlock::restart(app);
    crate::lock::refresh(app);
}

/// The login succeeded: remember it. A failure to write is only logged.
pub(crate) fn logged_in(app: &mut App) {
    if !app.has_resource::<Choices>() {
        return;
    }
    let (state, text) = {
        let mut c = app.resource_mut::<Choices>();
        c.logged_in();
        (c.state.clone(), c.memory.text())
    };
    let Some(path) = state else {
        return;
    };
    if let Err(e) = write_atomic(&path, &text) {
        tracing::warn!("remembering the login in {}: {e}", path.display());
    }
}

/// Write `text` beside `path` and rename it into place, so a crash or a
/// full disk leaves the previous state intact rather than half a file.
fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, text)?;
    match std::fs::rename(&temp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str) -> Session {
        Session {
            id: id.into(),
            name: id.to_uppercase(),
            command: format!("/usr/bin/{id}"),
            env: vec![],
        }
    }

    fn choices(memory: &str) -> Choices {
        let mut c = Choices {
            accounts: vec!["mecha".into(), "guest".into()],
            sessions: vec![session("mechanix"), session("other")],
            account: 0,
            session: 0,
            memory: Memory::parse(memory),
            state: None,
        };
        c.account = c
            .memory
            .account
            .as_ref()
            .and_then(|a| c.accounts.iter().position(|x| x == a))
            .unwrap_or(0);
        c.pick_session();
        c
    }

    #[test]
    fn the_memory_survives_its_file() {
        let m = Memory {
            account: Some("guest".into()),
            sessions: [
                ("guest".to_string(), "other".to_string()),
                ("mecha".to_string(), "mechanix".to_string()),
            ]
            .into(),
        };
        assert_eq!(Memory::parse(&m.text()), m);
        assert_eq!(Memory::parse("junk\nsession only\n"), Memory::default());
    }

    #[test]
    fn a_session_id_with_spaces_round_trips() {
        let m = Memory {
            account: Some("mecha".into()),
            sessions: [("mecha".to_string(), "My Session".to_string())].into(),
        };
        assert_eq!(Memory::parse(&m.text()), m);
    }

    #[test]
    fn an_atomic_write_replaces_the_file() {
        let dir = std::env::temp_dir().join(format!("mechanix-greeter-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("last-login");
        write_atomic(&path, "account mecha\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "account mecha\n");
        assert!(!dir.join("last-login.tmp").exists());
        write_atomic(&path, "account guest\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "account guest\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_last_account_and_its_session_come_back() {
        let c = choices("account guest\nsession guest other\n");
        assert_eq!(c.login().user, "guest");
        assert_eq!(c.login().command, "/usr/bin/other");
    }

    #[test]
    fn without_memory_the_defaults_are_first() {
        let c = choices("");
        assert_eq!((c.account, c.session), (0, 0));
        // Remembered names no longer there fall back too.
        let c = choices("account gone\nsession mecha removed\n");
        assert_eq!((c.account, c.session), (0, 0));
    }

    #[test]
    fn selecting_an_account_brings_its_own_session() {
        let mut c = choices("session guest other\n");
        assert!(!c.select_account(0));
        assert!(c.select_account(1));
        assert_eq!(c.login().user, "guest");
        assert_eq!(c.login().command, "/usr/bin/other");
        assert!(c.select_account(0));
        assert_eq!(c.login().command, "/usr/bin/mechanix");
        assert!(!c.select_account(99));
    }

    #[test]
    fn a_single_choice_is_not_offered() {
        let mut c = choices("");
        c.sessions.truncate(1);
        let p = c.picker_choices();
        assert_eq!(p.accounts, vec!["mecha", "guest"]);
        assert_eq!(p.account, 0);
        assert_eq!(p.account_name, "mecha");
        assert!(p.sessions.is_empty());
        assert!(!c.select_session(1));
    }

    #[test]
    fn a_login_is_remembered_for_its_account() {
        let mut c = choices("");
        assert!(c.select_session(1));
        c.logged_in();
        assert_eq!(
            Memory::parse(&c.memory.text()),
            Memory {
                account: Some("mecha".into()),
                sessions: [("mecha".to_string(), "other".to_string())].into(),
            }
        );
    }
}
