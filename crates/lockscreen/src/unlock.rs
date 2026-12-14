//! The unlock conversation: which method runs, what it asked, what was
//! typed, and what the view shows of it. One [`Unlock`] a lock: the lock
//! makes it afresh (see [`start`]).
//!
//! No method runs until the user reaches for the lock ([`reveal`]): a swipe
//! beginning on the glance screen, or any key. Starting one takes tens of
//! ms, well within the swipe, and most locks (idle, the power key, sleep)
//! are never reached for. The screen going off with nothing typed ends the
//! method running, so none waits through the dark or sleep.
//!
//! The typed method's [`Attempt`] goes through its [`Phase`]s: started,
//! asked, its answer checked, refused for a while after a wrong one, or,
//! the PIN only, held until its wait is over. The PIN's status comes from
//! its worker over PAM ([`FromWorker::PinStatus`]), and its wait is timed
//! here against `CLOCK_BOOTTIME`, which counts time asleep: its end is a
//! boot-clock timeout, due at once on waking if it passed in sleep. The
//! view only counts it down, from the screen coming back on.

use std::time::{Duration, Instant};

use mecha_wayland::prelude::*;
use rustix::time::{ClockId, clock_gettime};

use crate::auth::{self, AuthEvent, FromWorker, Method, Outcome};
use crate::lock;
use crate::view::{Entry, Notice, State, Tone, ViewModel};
use mxpin::MAX_DIGITS;

/// What the user did on the lock screen.
pub(crate) enum UserInput {
    Text(String),
    Backspace,
    /// The password field's text changed: the user is typing.
    Typed,
    Submit,
    /// Use this method instead.
    Switch(Method),
    /// A field's answer, sent as it stands.
    Answer(Secret),
    /// A swipe up began on the glance screen: the user is reaching for the
    /// lock, so its method starts (see [`reveal`]).
    Reveal,
    /// Show the input (from the glance screen).
    Expand,
    /// Back to the glance screen, dropping what was typed.
    Collapse,
    /// Select a greeter account by index (see `crate::greeter`).
    SelectAccount(usize),
    /// Select a greeter session by index.
    SelectSession(usize),
}
impl Signal for UserInput {}

/// An answer is out: checked, or its failure delay runs.
pub(crate) fn answering(app: &App) -> bool {
    matches!(
        app.resource::<Unlock>().attempt.phase,
        Phase::Checking | Phase::Refused
    )
}

/// Start the conversation afresh, as switching methods does: the greeter's
/// account or session changed under it. Nothing while an answer is out.
/// Returns whether it restarted.
pub(crate) fn restart(app: &mut App) -> bool {
    if answering(app) {
        return false;
    }
    {
        let mut u = app.resource_mut::<Unlock>();
        u.attempt.note = None;
        u.attempt.wrong = false;
        u.unavailable.clear();
        u.revealed = true;
    }
    next_attempt(app);
    true
}

/// A question PAM asked.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Prompt {
    /// Hidden as typed.
    secret: bool,
    text: String,
}

/// Where the typed method's attempt is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    /// Started; nothing asked yet. What is typed meanwhile waits for it.
    #[default]
    Starting,
    /// A question waits for its answer.
    Asked,
    /// The answer is out, being checked.
    Checking,
    /// The answer was wrong, and a failure delay runs before the next
    /// question.
    Refused,
    /// The PIN, refused before it asked anything: a wait runs. No worker,
    /// until `CLOCK_BOOTTIME` reaches the wait's deadline.
    Held,
    /// greetd itself failed: no worker runs, and none starts again until
    /// the user reaches for the lock. What it said stays.
    Failed,
}

/// What `finished` should do once `Unlock` has absorbed a worker's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DoneAction {
    /// Settled on swipe-to-unlock (`nothing_asked = true`); refresh the view.
    Refresh,
    /// Authenticated after asking; open the lock.
    Unlock,
    /// Stay held for the remaining `Duration` and refresh the view.
    Hold(Duration),
    /// Start the next attempt.
    NextAttempt,
}

/// Where a held PIN's wait stands against `CLOCK_BOOTTIME`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeldWait {
    NotHeld,
    StillWaiting(Duration),
    Expired,
}

/// One run of the typed method, from its start to its outcome.
#[derive(Default)]
struct Attempt {
    method: Option<Method>,
    phase: Phase,
    /// The last question asked.
    prompt: Option<Prompt>,
    /// How many questions were asked.
    prompts: u32,
    /// The last answer was wrong: a failure delay said so, or the attempt
    /// before this one failed.
    wrong: bool,
    /// What PAM said during the attempt.
    note: Option<Notice>,
    /// This attempt's stack said something to do (`pam_u2f`'s "touch
    /// your key"): a success after it was the user's doing.
    cued: bool,
    /// The PIN typed so far, ASCII digits; or a password answered before
    /// anything asked for it. (The view's field holds a password as it is
    /// typed.) Kept until a prompt takes it.
    typed: Secret,
    /// What was typed was submitted: it goes as soon as it is asked for.
    submitted: bool,
}

impl Attempt {
    /// Keys are taken: nothing is out, nor held.
    fn typing(&self) -> bool {
        matches!(self.phase, Phase::Starting | Phase::Asked)
    }

    fn held(&self) -> bool {
        self.phase == Phase::Held
    }

    /// The method's own secret is asked for: its first question, a hidden
    /// one, or none yet. It stays so while its answer is checked.
    fn first_secret(&self) -> bool {
        self.prompts <= 1 && self.prompt.as_ref().is_none_or(|p| p.secret)
    }

    /// The PIN is typed on the numpad: the PIN method's first secret.
    /// Anything it asks after that goes in the field.
    fn on_numpad(&self) -> bool {
        self.method == Some(Method::Pin) && self.first_secret()
    }

    /// Clear "Incorrect …", ours and PAM's error, when the user types again
    /// or re-locks.
    fn forget_wrong(&mut self) {
        self.wrong = false;
        if self.note.as_ref().is_some_and(|n| n.tone == Tone::Error) {
            self.note = None;
        }
    }
}

fn clock_boottime() -> Duration {
    let ts = clock_gettime(ClockId::Boottime);
    Duration::new(
        ts.tv_sec.max(0) as u64,
        ts.tv_nsec.clamp(0, 999_999_999) as u32,
    )
}

/// The conversation since the lock went up.
#[derive(Default)]
pub(crate) struct Unlock {
    /// The methods configured, in order: the first available is offered
    /// first.
    methods: Vec<Method>,
    /// The user reached for the lock ([`reveal`]): a method runs, or ran.
    revealed: bool,
    /// Methods found unavailable since the lock went up.
    unavailable: Vec<Method>,
    /// Methods that have asked something since the lock went up. Only
    /// these show: a later attempt with one shows its input from the start,
    /// a first one only once it asks.
    asked: Vec<Method>,
    /// The method chosen with [`UserInput::Switch`].
    preferred: Option<Method>,
    attempt: Attempt,
    /// The input shows; otherwise the glance screen: the time, and a swipe
    /// up to expand.
    expanded: bool,
    /// A method succeeded without asking anything (an account with no
    /// password): the lock opens with a swipe up.
    nothing_asked: bool,
    /// How many digits the PIN has, as its status last said.
    pin_digits: Option<usize>,
    /// When the PIN's active wait ends on `CLOCK_BOOTTIME`, if the current
    /// PIN worker reported one.
    wait_until_boot: Option<Duration>,
    /// The timeout at the end of the held PIN's wait.
    wait_ends: Option<Token>,
    #[cfg(test)]
    boot_offset: Duration,
}
impl Resource for Unlock {}

impl Unlock {
    fn boot_now(&self) -> Duration {
        let now = clock_boottime();
        #[cfg(test)]
        let now = now + self.boot_offset;
        now
    }

    fn wait_left(&self) -> Duration {
        self.wait_until_boot.map_or(Duration::ZERO, |until| {
            until.saturating_sub(self.boot_now())
        })
    }

    /// The lock opens with a swipe up: no method is configured, or one
    /// needs nothing typed.
    fn swipe_unlocks(&self) -> bool {
        self.methods.is_empty() || self.nothing_asked
    }

    /// The methods still worth trying, preferred first.
    fn candidates(&self) -> Vec<Method> {
        let mut methods: Vec<Method> = self
            .methods
            .iter()
            .copied()
            .filter(|m| !self.unavailable.contains(m))
            .collect();
        if let Some(i) = methods.iter().position(|m| Some(*m) == self.preferred) {
            methods[..=i].rotate_right(1);
        }
        methods
    }

    /// What was typed is a whole answer: every digit of the PIN, or a
    /// password.
    fn typed_whole(&self) -> bool {
        let typed = self.attempt.typed.len();
        if self.attempt.on_numpad() {
            Some(typed) == self.pin_digits
        } else {
            typed > 0
        }
    }

    /// Begin a fresh [`Attempt`] for `started` (or settle with none left).
    fn begin_attempt(&mut self, started: Option<Method>) {
        let none_configured = self.methods.is_empty();
        // What was said about the last attempt stays until this one says
        // something; with nothing left to start, say so.
        let note = if started.is_none()
            && !none_configured
            && !self
                .attempt
                .note
                .as_ref()
                .is_some_and(|n| n.tone == Tone::Error)
        {
            Some(Notice {
                text: "No way to unlock is set up".into(),
                tone: Tone::Error,
            })
        } else {
            self.attempt.note.take()
        };
        // A wrong answer is still news to the method that got it.
        let wrong = self.attempt.wrong && self.attempt.method == started;
        self.wait_until_boot = None;
        self.attempt = Attempt {
            method: started,
            note,
            wrong,
            typed: Secret::with_capacity(MAX_DIGITS),
            ..Attempt::default()
        };
    }

    /// The method, if a question of its waits for an answer; if so, the
    /// answer is out from now on.
    fn take_turn(&mut self) -> Option<Method> {
        if self.attempt.phase != Phase::Asked {
            return None;
        }
        let a = &mut self.attempt;
        a.phase = Phase::Checking;
        a.submitted = false;
        a.wrong = false;
        a.note = None;
        let method = a.method;
        if method == Some(Method::Pin) {
            self.wait_until_boot = None;
        }
        method
    }

    /// Absorb a non-verdict message from `method`'s worker; returns whether
    /// an early-submitted answer is ready to send now.
    fn on_worker_message(
        &mut self,
        method: Method,
        message: &FromWorker,
        auto_submit: bool,
    ) -> bool {
        match message {
            FromWorker::Prompt { secret, text } => {
                if !self.asked.contains(&method) {
                    self.asked.push(method);
                }
                let a = &mut self.attempt;
                a.prompt = Some(Prompt {
                    secret: *secret,
                    text: text.trim_end_matches([':', ' ']).to_string(),
                });
                a.prompts += 1;
                a.phase = Phase::Asked;
            }
            FromWorker::Info(text) => {
                add_note(&mut self.attempt.note, text, false);
                self.attempt.cued = true;
            }
            FromWorker::Error(text) => add_note(&mut self.attempt.note, text, true),
            FromWorker::Delay => {
                self.attempt.phase = Phase::Refused;
                self.attempt.wrong = true;
            }
            FromWorker::PinStatus(s) if method == Method::Pin => {
                let now = self.boot_now();
                self.wait_until_boot = (s.set() && s.waiting()).then(|| now + s.wait);
                if s.set() {
                    let digits = usize::from(s.digits);
                    self.pin_digits = Some(digits);
                    let a = &mut self.attempt;
                    if a.on_numpad() && a.typing() && !a.submitted {
                        let had_excess = a.typed.len() > digits;
                        while a.typed.len() > digits {
                            a.typed.pop();
                        }
                        if !had_excess && auto_submit && a.typed.len() == digits {
                            a.submitted = true;
                        }
                    }
                }
            }
            FromWorker::PinStatus(_) => {}
            FromWorker::Done(_) => unreachable!("handled before on_worker_message"),
        }
        // An answer submitted before it was asked for goes now.
        self.attempt.phase == Phase::Asked && self.attempt.submitted && self.typed_whole()
    }

    /// Absorb `method`'s verdict and decide what follows. `greetd`: the
    /// login is greetd's, so an `Error` is not this method being unusable.
    fn on_worker_done(&mut self, method: Method, outcome: Outcome, greetd: bool) -> DoneAction {
        let prompts = self.attempt.prompts;
        match outcome {
            Outcome::Success if prompts == 0 && !self.attempt.cued => {
                // Nothing was asked or said: there is no secret to wait for,
                // but the user still swipes, rather than the lock opening by
                // itself. A stack that told them what to do (touch a key)
                // and then succeeded opens: they did it.
                self.nothing_asked = true;
                return DoneAction::Refresh;
            }
            Outcome::Success => return DoneAction::Unlock,
            Outcome::Wait if method == Method::Pin && self.wait_until_boot.is_some() => {
                let left = self.wait_left();
                if !left.is_zero() {
                    self.attempt.phase = Phase::Held;
                    return DoneAction::Hold(left);
                }
                self.attempt.wrong = false;
                self.attempt.note = None;
                self.wait_until_boot = None;
                return DoneAction::NextAttempt;
            }
            _ => {}
        }
        // A failure after a question answered it wrong: its conversation
        // waited on the answer.
        let answered = prompts > 0;
        if outcome == Outcome::Failed && answered {
            // Wrong: try again, keeping what PAM said, if anything.
            self.attempt.wrong = true;
        } else if outcome == Outcome::Error && greetd {
            // greetd itself failed (a session that could not start, a lost
            // client): not a reason to stop offering the only login. Keep
            // what it said, run no worker, and wait for the user to reach
            // for the lock again (see `reveal`): starting afresh at once
            // would spin on a greetd that stays down.
            self.attempt.phase = Phase::Failed;
            self.attempt.wrong = false;
            return DoneAction::Refresh;
        } else {
            // Failed without asking anything (a stack that only denies),
            // unavailable, held without a status wait, or broken: skip it
            // until the next lock.
            if outcome != Outcome::Error {
                self.attempt.note = None;
            }
            self.unavailable.push(method);
        }
        DoneAction::NextAttempt
    }

    /// Check whether a held PIN's wait still runs or has ended on
    /// `CLOCK_BOOTTIME`.
    fn poll_held_wait(&mut self) -> HeldWait {
        if !self.attempt.held() {
            return HeldWait::NotHeld;
        }
        let left = self.wait_left();
        if !left.is_zero() {
            HeldWait::StillWaiting(left)
        } else {
            self.attempt.wrong = false;
            self.attempt.note = None;
            self.wait_until_boot = None;
            HeldWait::Expired
        }
    }

    /// Append typed ASCII digits on the PIN numpad, up to its known length.
    fn push_digits(&mut self, text: &str) {
        self.expanded = true;
        let digits = self.pin_digits.unwrap_or(MAX_DIGITS);
        let a = &mut self.attempt;
        if a.typing() && !a.submitted && a.on_numpad() {
            for digit in text.bytes().filter(u8::is_ascii_digit) {
                if a.typed.len() < digits {
                    a.typed.push(digit);
                    a.forget_wrong();
                }
            }
        }
    }

    /// The line under the entry. Held, the view says why, and how long.
    fn message(&self, entry: Entry, caps_lock: bool) -> Option<Notice> {
        let a = &self.attempt;
        // Said while the answer is checked: the stack's next step, such as
        // a key to touch. Sending the answer cleared the note before it.
        let note = a.note.as_ref().filter(|n| !n.text.is_empty());
        let (text, tone) = if a.held() {
            return None;
        } else if a.phase == Phase::Checking {
            if let Some(n) = note {
                return Some(n.clone());
            }
            ("Unlocking…".into(), Tone::Plain)
        } else if matches!(entry, Entry::Password { .. }) && caps_lock {
            ("Caps Lock is on".into(), Tone::Accent)
        } else if let Some(n) = note {
            return Some(n.clone());
        } else if a.wrong {
            let what = if a.method == Some(Method::Pin) {
                "PIN"
            } else {
                "password"
            };
            (format!("Incorrect {what}."), Tone::Error)
        } else {
            return None;
        };
        Some(Notice { text, tone })
    }

    /// What the view shows of the conversation.
    pub(crate) fn model(&self, caps_lock: bool, keyboard: bool, auto_submit: bool) -> ViewModel {
        let a = &self.attempt;
        // A method shows once it has asked something: one that fails
        // without asking (no PIN set) never shows at all. The PIN held for
        // its wait shows: it is set. One switched to shows at once: its
        // stack can take a while to ask (pam_unix's `nullok` hashes an
        // empty password first), and what is typed meanwhile waits for it.
        let shown = a.method.filter(|m| {
            self.asked.contains(m)
                || a.held()
                || a.phase == Phase::Failed
                || self.preferred == Some(*m)
        });
        let entry = match (shown, self.swipe_unlocks()) {
            (_, true) => Entry::Unlock,
            (Some(_), _) if a.on_numpad() => Entry::Pin,
            (Some(_), _) => Entry::Password {
                secret: a.prompt.as_ref().is_none_or(|p| p.secret),
            },
            (None, false) => Entry::None,
        };
        // The method's own secret is asked for by name, whatever PAM calls
        // it. Anything after it, PAM's words.
        let title = match (shown, &a.prompt) {
            (None, _) => None,
            (Some(_), _) if a.held() => Some("PIN disabled".into()),
            (Some(Method::Pin), _) if a.first_secret() => Some("Enter PIN".into()),
            (Some(Method::Password), _) if a.first_secret() => Some("Enter password".into()),
            (_, p) => p.as_ref().map(|p| p.text.clone()),
        };
        let state = match a.phase {
            Phase::Starting | Phase::Asked => State::Open { wrong: a.wrong },
            // No worker runs: the field takes the next try's typing, and
            // reaching for the lock starts it (see `reveal`).
            Phase::Failed => State::Open { wrong: false },
            Phase::Checking => State::Checking,
            Phase::Refused => State::Refused,
            Phase::Held => State::Held {
                until: Instant::now() + self.wait_left(),
            },
        };
        ViewModel {
            expanded: self.expanded,
            entry,
            title,
            typed: a.typed.len(),
            pin_digits: self.pin_digits.unwrap_or(0),
            message: self.message(entry, caps_lock),
            state,
            auto_submit,
            keyboard,
            switch: a
                .method
                .filter(|_| !self.swipe_unlocks())
                .and_then(|current| self.candidates().into_iter().find(|m| *m != current)),
            // The greeter's, which `lock::refresh` adds.
            greeter: crate::greeter::PickerChoices::default(),
        }
    }
}

pub(crate) fn install(app: &mut App) {
    app.init_resource::<Unlock>()
        .system(on_auth)
        .system(on_input)
        .system(on_timeout)
        // The lock screen's own output: the others show nothing of it.
        .system(|app, e: &OutputPowerChanged| {
            if lock::view_output(app) != Some(e.output) {
                return;
            }
            if !e.on {
                // Back to the glance screen, for when it is next on.
                collapse(app);
                rest(app);
            } else {
                // A wait's countdown, as the time asleep left it.
                lock::refresh(app);
            }
        });
}

/// A fresh conversation with `methods`, for a lock just up. Its first
/// method starts when the user reaches for the lock ([`reveal`]).
pub(crate) fn start(app: &mut App, methods: Vec<Method>) {
    replace(
        app,
        Unlock {
            methods,
            ..Unlock::default()
        },
    );
    lock::refresh(app);
}

/// The user reached for the lock: start its best method, unless one runs.
/// A failed login (see [`Phase::Failed`]) starts afresh here: reaching
/// again is the retry, never an automatic one.
fn reveal(app: &mut App) {
    let failed = app.resource::<Unlock>().attempt.phase == Phase::Failed;
    if failed || !std::mem::replace(&mut app.resource_mut::<Unlock>().revealed, true) {
        next_attempt(app);
    }
}

/// The screen went off: end a method that is only waiting, nothing typed
/// for it, so none runs through the dark. One checking an answer, or the
/// PIN held for its wait, stays. The next reach starts it again, keeping
/// what was said about the last try.
fn rest(app: &mut App) {
    let method = {
        let mut u = app.resource_mut::<Unlock>();
        let a = &u.attempt;
        let idle = a.typing() && !a.submitted && a.typed.is_empty();
        if !u.revealed || !idle {
            return;
        }
        u.revealed = false;
        u.attempt.method
    };
    if let Some(m) = method {
        auth::cancel(app, m);
    }
}

/// The lock came down: forget the conversation.
pub(crate) fn end(app: &mut App) {
    replace(app, Unlock::default());
}

/// Replace the conversation, calling off its wait's timeout.
fn replace(app: &mut App, new: Unlock) {
    let (mut u, mut ring) = app.query::<(ResMut<Unlock>, ResMut<Ring>)>();
    if let Some(t) = u.wait_ends {
        ring.abandon(t);
    }
    *u = new;
}

/// Start the best method left, ending the one before, or settle on a swipe
/// up to unlock or on nothing to type.
fn next_attempt(app: &mut App) {
    let (candidates, before) = {
        let (mut u, mut ring) = app.query::<(ResMut<Unlock>, ResMut<Ring>)>();
        if let Some(t) = u.wait_ends.take() {
            ring.abandon(t);
        }
        (u.candidates(), u.attempt.method)
    };
    if let Some(m) = before {
        auth::cancel(app, m);
    }
    let mut started = None;
    for m in candidates {
        if auth::start(app, m) {
            started = Some(m);
            break;
        }
        app.resource_mut::<Unlock>().unavailable.push(m);
    }
    app.resource_mut::<Unlock>().begin_attempt(started);
    lock::refresh(app);
}

/// Answer the question with `answer`. Nothing while one is out or with
/// nothing asked.
fn send(app: &mut App, answer: &Secret) {
    let method = app.resource_mut::<Unlock>().take_turn();
    if let Some(m) = method {
        auth::answer(app, m, answer.as_bytes());
    }
    lock::refresh(app);
}

/// Send what was typed. Kept while nothing asks for it.
fn send_typed(app: &mut App) {
    let pair = {
        let mut u = app.resource_mut::<Unlock>();
        u.take_turn().map(|m| {
            let typed = std::mem::replace(&mut u.attempt.typed, Secret::with_capacity(MAX_DIGITS));
            (m, typed)
        })
    };
    if let Some((m, typed)) = pair {
        auth::answer(app, m, typed.as_bytes());
    }
    lock::refresh(app);
}

/// Back to the glance screen: what was typed goes.
fn collapse(app: &mut App) {
    {
        let mut u = app.resource_mut::<Unlock>();
        if !u.expanded {
            return;
        }
        u.expanded = false;
        u.attempt.typed = Secret::with_capacity(MAX_DIGITS);
        u.attempt.submitted = false;
        u.attempt.forget_wrong();
    }
    lock::refresh(app);
}

/// Wake when the held PIN's wait, `wait` from now, ends, asleep or not.
fn time_wait(app: &mut App, wait: Duration) {
    let (mut u, mut ring) = app.query::<(ResMut<Unlock>, ResMut<Ring>)>();
    if let Some(t) = u.wait_ends.replace(ring.timeout_boottime(wait)) {
        ring.abandon(t);
    }
}

fn check_held_wait(app: &mut App) {
    match app.resource_mut::<Unlock>().poll_held_wait() {
        HeldWait::NotHeld => {}
        HeldWait::StillWaiting(left) => {
            time_wait(app, left);
            lock::refresh(app);
        }
        HeldWait::Expired => next_attempt(app),
    }
}

fn on_timeout(app: &mut App, e: &IoEvent) {
    {
        let (mut u, mut ring) = app.query::<(ResMut<Unlock>, ResMut<Ring>)>();
        if u.wait_ends != Some(e.token) {
            return;
        }
        u.wait_ends = None;
        ring.finish(e.token);
    }
    if lock::is_locked(app) {
        check_held_wait(app);
    }
}

/// Add what PAM said to `note`. faillock says two things in a row
/// (locked, and for how long): keep both.
fn add_note(note: &mut Option<Notice>, text: &str, error: bool) {
    let text = text.trim();
    let tone = |error| if error { Tone::Error } else { Tone::Plain };
    *note = Some(match note.take() {
        Some(n) if !n.text.is_empty() => Notice {
            text: format!("{} {text}", n.text),
            tone: tone(error || n.tone == Tone::Error),
        },
        _ => Notice {
            text: text.to_string(),
            tone: tone(error),
        },
    });
}

fn on_auth(app: &mut App, e: &AuthEvent) {
    if app.resource::<Unlock>().attempt.method != Some(e.method) {
        return;
    }
    if let FromWorker::Done(outcome) = e.message {
        finished(app, e.method, outcome);
        return;
    }
    let auto_submit = app
        .resource::<crate::settings::LookAndFeel>()
        .pin_auto_submit;
    let send_now =
        app.resource_mut::<Unlock>()
            .on_worker_message(e.method, &e.message, auto_submit);
    if send_now {
        send_typed(app);
    } else {
        lock::refresh(app);
    }
}

fn finished(app: &mut App, method: Method, outcome: Outcome) {
    // The greeter's success has greetd starting the session already: it
    // goes now, swipe or not, or greetd kills it.
    if outcome == Outcome::Success && lock::is_greeter(app) {
        crate::greeter::logged_in(app);
        lock::unlock(app);
        return;
    }
    let greetd = lock::is_greeter(app);
    match app
        .resource_mut::<Unlock>()
        .on_worker_done(method, outcome, greetd)
    {
        DoneAction::Refresh => lock::refresh(app),
        DoneAction::Unlock => lock::unlock(app),
        DoneAction::Hold(left) => {
            time_wait(app, left);
            lock::refresh(app);
        }
        DoneAction::NextAttempt => next_attempt(app),
    }
}

/// Send the PIN if all its digits are in: now, or as soon as it is asked
/// for.
fn submit_pin(app: &mut App) {
    let whole = {
        let mut guard = app.resource_mut::<Unlock>();
        let u = &mut *guard;
        let whole = u.attempt.on_numpad() && u.attempt.typing() && u.typed_whole();
        u.attempt.submitted |= whole;
        whole
    };
    if whole {
        send_typed(app);
    } else {
        lock::refresh(app);
    }
}

fn on_input(app: &mut App, e: &UserInput) {
    if !lock::is_locked(app) {
        return;
    }
    if let UserInput::Switch(m) = e {
        {
            let mut u = app.resource_mut::<Unlock>();
            // Not while an answer is out: switching back would start the
            // method afresh, skipping its failure delay. The view offers no
            // switch then either.
            if matches!(u.attempt.phase, Phase::Checking | Phase::Refused) {
                return;
            }
            u.preferred = Some(*m);
            u.attempt.note = None;
            u.attempt.wrong = false;
            u.revealed = true;
        }
        next_attempt(app);
        return;
    }
    // The greeter's choices: the login changes, then starts afresh.
    match e {
        UserInput::SelectAccount(i) => {
            crate::greeter::select_account(app, *i);
            return;
        }
        UserInput::SelectSession(i) => {
            crate::greeter::select_session(app, *i);
            return;
        }
        _ => {}
    }
    // Anything but going back is reaching for the lock.
    if !matches!(e, UserInput::Collapse) {
        reveal(app);
    }
    match e {
        UserInput::Switch(_)
        | UserInput::Reveal
        | UserInput::SelectAccount(_)
        | UserInput::SelectSession(_) => {}
        UserInput::Expand => {
            app.resource_mut::<Unlock>().expanded = true;
            lock::refresh(app);
        }
        UserInput::Collapse => collapse(app),
        UserInput::Typed => {
            app.resource_mut::<Unlock>().attempt.forget_wrong();
            lock::refresh(app);
        }
        UserInput::Answer(answer) => {
            let early = {
                let a = &mut app.resource_mut::<Unlock>().attempt;
                let early = a.phase == Phase::Starting && a.method.is_some();
                if early {
                    a.typed = Secret::from(answer.as_bytes().to_vec());
                    a.submitted = true;
                }
                early
            };
            if early {
                lock::refresh(app);
            } else {
                send(app, answer);
            }
        }
        UserInput::Submit if app.resource::<Unlock>().swipe_unlocks() => lock::unlock(app),
        UserInput::Submit => {
            app.resource_mut::<Unlock>().expanded = true;
            submit_pin(app);
        }
        // PIN digits, as many as the PIN has; with auto-submit, the last
        // sends it. Typing on the glance screen opens the input, and counts.
        UserInput::Text(t) => {
            app.resource_mut::<Unlock>().push_digits(t);
            if app
                .resource::<crate::settings::LookAndFeel>()
                .pin_auto_submit
            {
                submit_pin(app);
            } else {
                lock::refresh(app);
            }
        }
        UserInput::Backspace => {
            {
                let mut u = app.resource_mut::<Unlock>();
                u.expanded = true;
                if u.attempt.typing() && !u.attempt.submitted {
                    u.attempt.typed.pop();
                }
            }
            lock::refresh(app);
        }
    }
}

#[cfg(test)]
mod tests {
    use mxpin::Status;

    use super::*;

    fn pin_conversation() -> Unlock {
        let mut u = Unlock {
            methods: vec![Method::Pin, Method::Password],
            ..Unlock::default()
        };
        u.begin_attempt(Some(Method::Pin));
        u
    }

    fn password_conversation() -> Unlock {
        let mut u = Unlock {
            methods: vec![Method::Password],
            ..Unlock::default()
        };
        u.begin_attempt(Some(Method::Password));
        u
    }

    const TOUCH: &str = "Please touch the device.";

    /// A key after the password (`pam_u2f`): its cue shows while the
    /// password is checked, not "Unlocking…".
    #[test]
    fn a_cue_after_the_answer_shows_while_checking() {
        let mut u = password_conversation();
        let prompt = FromWorker::Prompt {
            secret: true,
            text: "Password: ".into(),
        };
        u.on_worker_message(Method::Password, &prompt, false);
        assert_eq!(u.take_turn(), Some(Method::Password));
        let message = |u: &Unlock| u.model(false, false, false).message.map(|m| m.text);
        assert_eq!(message(&u).as_deref(), Some("Unlocking…"));
        u.on_worker_message(Method::Password, &FromWorker::Info(TOUCH.into()), false);
        assert_eq!(message(&u).as_deref(), Some(TOUCH));
        assert_eq!(
            u.on_worker_done(Method::Password, Outcome::Success, false),
            DoneAction::Unlock
        );
    }

    /// A key alone: nothing asked, but its cue said what to do, and the
    /// success after it opens the lock.
    #[test]
    fn a_cued_success_opens_without_a_swipe() {
        let mut u = password_conversation();
        u.on_worker_message(Method::Password, &FromWorker::Info(TOUCH.into()), false);
        assert_eq!(
            u.model(false, false, false)
                .message
                .map(|m| m.text)
                .as_deref(),
            Some(TOUCH)
        );
        assert_eq!(
            u.on_worker_done(Method::Password, Outcome::Success, false),
            DoneAction::Unlock
        );
    }

    /// Nothing asked or said (no password): still a swipe, even with what
    /// the attempt before said kept on screen.
    #[test]
    fn a_silent_success_still_waits_for_a_swipe() {
        let mut u = password_conversation();
        u.attempt.note = Some(Notice {
            text: "Incorrect password.".into(),
            tone: Tone::Error,
        });
        u.begin_attempt(Some(Method::Password));
        assert!(u.attempt.note.is_some());
        assert_eq!(
            u.on_worker_done(Method::Password, Outcome::Success, false),
            DoneAction::Refresh
        );
        assert!(u.swipe_unlocks());
    }

    #[test]
    fn pin_status_sets_length_and_auto_submits_exact_early_digits() {
        let mut u = pin_conversation();
        u.push_digits("1234");
        assert!(!u.attempt.submitted);

        let status = Status {
            digits: 4,
            attempts_left: 3,
            wait: Duration::ZERO,
        };
        assert!(!u.on_worker_message(Method::Pin, &FromWorker::PinStatus(status), true));
        assert_eq!(u.pin_digits, Some(4));
        assert!(u.attempt.submitted);

        let prompt = FromWorker::Prompt {
            secret: true,
            text: "PIN: ".into(),
        };
        assert!(u.on_worker_message(Method::Pin, &prompt, true));
        assert_eq!(u.take_turn(), Some(Method::Pin));
    }

    #[test]
    fn pin_status_truncates_excess_early_digits_without_submitting() {
        let mut u = pin_conversation();
        u.push_digits("12345");

        let status = Status {
            digits: 4,
            attempts_left: 3,
            wait: Duration::ZERO,
        };
        assert!(!u.on_worker_message(Method::Pin, &FromWorker::PinStatus(status), true));
        assert_eq!(u.attempt.typed.as_bytes(), b"1234");
        assert!(!u.attempt.submitted);
    }

    #[test]
    fn wrong_pin_keeps_pam_error_message_across_restart() {
        let mut u = pin_conversation();
        u.on_worker_message(
            Method::Pin,
            &FromWorker::PinStatus(Status {
                digits: 4,
                attempts_left: 3,
                wait: Duration::ZERO,
            }),
            true,
        );
        u.on_worker_message(
            Method::Pin,
            &FromWorker::Prompt {
                secret: true,
                text: "PIN: ".into(),
            },
            true,
        );
        assert_eq!(u.take_turn(), Some(Method::Pin));

        u.on_worker_message(
            Method::Pin,
            &FromWorker::Error("Incorrect PIN. 2 attempts left.".into()),
            true,
        );
        u.on_worker_message(Method::Pin, &FromWorker::Delay, true);
        assert_eq!(
            u.model(false, false, true).message.map(|m| m.text),
            Some("Incorrect PIN. 2 attempts left.".into())
        );

        assert_eq!(
            u.on_worker_done(Method::Pin, Outcome::Failed, false),
            DoneAction::NextAttempt
        );
        u.begin_attempt(Some(Method::Pin));
        assert_eq!(
            u.model(false, false, true).message.map(|m| m.text),
            Some("Incorrect PIN. 2 attempts left.".into())
        );
    }

    #[test]
    fn held_pin_resyncs_across_sleep_and_restarts_when_boottime_expires() {
        let mut u = pin_conversation();
        u.on_worker_message(
            Method::Pin,
            &FromWorker::PinStatus(Status {
                digits: 6,
                attempts_left: 0,
                wait: Duration::from_secs(30),
            }),
            true,
        );
        let action = u.on_worker_done(Method::Pin, Outcome::Wait, false);
        assert!(matches!(action, DoneAction::Hold(d) if d > Duration::from_secs(25)));

        let m = u.model(false, false, true);
        assert_eq!(m.title.as_deref(), Some("PIN disabled"));
        assert!(matches!(m.state, State::Held { until } if until > Instant::now()));

        // Simulate 10s in suspend: still held, ~20s left.
        u.boot_offset += Duration::from_secs(10);
        match u.poll_held_wait() {
            HeldWait::StillWaiting(left) => {
                assert!(left <= Duration::from_secs(20) && left > Duration::from_secs(15));
            }
            other => panic!("expected StillWaiting, got {other:?}"),
        }

        // Simulate another 21s in suspend: wait has expired, restart PIN.
        u.boot_offset += Duration::from_secs(21);
        assert_eq!(u.poll_held_wait(), HeldWait::Expired);
        assert!(!u.attempt.wrong);
        assert_eq!(u.wait_until_boot, None);
    }

    #[test]
    fn wait_verdict_without_waiting_status_marks_pin_unavailable() {
        let mut u = pin_conversation();
        assert_eq!(
            u.on_worker_done(Method::Pin, Outcome::Wait, false),
            DoneAction::NextAttempt
        );
        assert_eq!(u.candidates(), vec![Method::Password]);
    }

    #[test]
    fn a_greetd_error_keeps_the_only_login_and_its_message() {
        let mut u = password_conversation();
        u.on_worker_message(
            Method::Password,
            &FromWorker::Error("greetd: a session is already scheduled".into()),
            false,
        );
        // No worker starts again by itself: the user reaching for the
        // lock is the retry (see `reveal`).
        assert_eq!(
            u.on_worker_done(Method::Password, Outcome::Error, true),
            DoneAction::Refresh
        );
        assert_eq!(u.attempt.phase, Phase::Failed);
        assert_eq!(u.candidates(), vec![Method::Password]);
        let m = u.model(false, false, false);
        assert_eq!(m.entry, Entry::Password { secret: true });
        assert_eq!(m.state, State::Open { wrong: false });
        assert_eq!(
            m.message.map(|m| m.text),
            Some("greetd: a session is already scheduled".into())
        );
    }

    #[test]
    fn starting_nothing_keeps_an_existing_error_note() {
        let mut u = password_conversation();
        u.attempt.note = Some(Notice {
            text: "greetd: no such session".into(),
            tone: Tone::Error,
        });
        u.begin_attempt(None);
        assert_eq!(
            u.model(false, false, false).message.map(|m| m.text),
            Some("greetd: no such session".into())
        );
    }

    #[test]
    fn typing_a_new_pin_clears_incorrect() {
        let mut u = pin_conversation();
        u.attempt.wrong = true;
        u.attempt.note = Some(Notice {
            text: "Incorrect PIN. 2 attempts left.".into(),
            tone: Tone::Error,
        });
        u.push_digits("4");
        assert!(!u.attempt.wrong);
        assert_eq!(u.model(false, false, false).message, None);
    }
}
