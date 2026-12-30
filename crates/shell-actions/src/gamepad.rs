//! The gamepad's way into the shell: its buttons and left stick become
//! [`ShellAction`]s, [`NavIntent`]s and [`KeysIntent`]s.
//!
//! - The pad is the on-screen keyboard's while its keys show and have
//!   something to type into ([`keys_take_pad`]), over an app too. Else it is
//!   the shell's while one of the shell's windows has the keyboard
//!   ([`KeyboardWindow`]), and the app's otherwise. Actions are heard
//!   either way.
//! - A pad heard through InputPlumber goes to the app only while it is the
//!   app's ([`GamepadRoute`]). Any other pad the app hears as ever.
//! - Guide is a button of its own and a modifier. Alone it acts when let go
//!   of, unless another button was pressed meanwhile. While it is held,
//!   nothing navigates.
//! - One chord presses Guide for the app instead ([`SendGuide`]), as ours is
//!   kept from it.
//! - A held direction repeats. It stops when the keyboard moves to another
//!   window or the pad changes hands, so it can't run on in a screen that
//!   just opened, or over keys that just came up.
//! - Selecting a text field asks for the keys, even with a keyboard
//!   attached.
//! - With the screen off the pad does nothing.
//! - Every use of it is reported to the compositor, over an app too, so the
//!   screen stays on ([`report_activity`]).
//!
//! [`Adapter`] decides; it knows no clock or app. The rest feeds it.

use std::time::{Duration, Instant};

use input_devices::{
    Axis, Button, DeviceId, GamepadAxis, GamepadButton, GamepadLost, GamepadRoute, SendGuide,
};
use keyboard::{KeysIntent, PadKey, keys_take_pad, note_pad_use, show_keyboard};
use mecha_wayland::prelude::*;
use services::report_activity;

use crate::ShellAction;

/// Before the first repeat of a held direction, and between the next ones:
/// the compositor's for shortcuts.
const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_INTERVAL: Duration = Duration::from_millis(120);
/// How long closing an app takes: it can't be undone.
const HOLD: Duration = Duration::from_secs(1);

/// How far the stick goes to mean a direction, and comes back to stop
/// meaning it: apart, so it doesn't flicker between the two.
const STICK_ON: i32 = i16::MAX as i32 / 2;
const STICK_OFF: i32 = i16::MAX as i32 * 35 / 100;
/// How far an axis goes to count as use: past where a worn stick rests.
const IN_USE: i32 = i16::MAX as i32 / 4;

/// Signals [`ShellAction`]s, [`NavIntent`]s and [`KeysIntent`]s for the
/// gamepads, as the `org.mechanix.shortcuts` settings say. Install after
/// `ConfigModule`, `InteractivityModule`, `WaylandModule` and
/// `InputPlumberModule`.
pub struct GamepadModule;

impl Module for GamepadModule {
    fn install(self, app: &mut App) {
        app.init_resource::<Gamepads>()
            .init_resource::<GamepadRoute>()
            .system(on_button)
            .system(on_axis)
            .system(on_lost)
            .system(on_keyboard_window)
            .system(on_output_power)
            .system(on_timer)
            .system(route);
        if app.has_resource::<Wayland>() {
            app.add_module(OutputPowerModule);
        }
        crate::settings::install(app);
        crate::emulated_pad::install(app);
    }
}

/// A button, by itself or while Guide is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chord {
    pub guide: bool,
    pub button: Button,
}

impl Chord {
    pub fn alone(button: Button) -> Self {
        Self {
            guide: false,
            button,
        }
    }
}

/// What a button does while the keys have the pad, besides moving, pressing
/// the highlighted key and going back, which are as in the shell's windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Typing {
    Press(PadKey),
    CaretLeft,
    CaretRight,
}

/// What a chord does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Does {
    Action(ShellAction),
    /// Press Guide for the app, if the pad is its.
    SendGuide,
}

/// What the buttons do. No chord is there twice, nor a button in `nav` or in
/// `typing`; what those two share is told apart by who has the pad.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PadBindings {
    pub actions: Vec<(Chord, Does)>,
    pub nav: Vec<(Button, NavIntent)>,
    pub typing: Vec<(Button, Typing)>,
}

impl PadBindings {
    pub fn action(&self, chord: Chord) -> Option<Does> {
        let found = self.actions.iter().find(|(c, _)| *c == chord);
        found.map(|(_, does)| *does)
    }

    pub fn nav(&self, button: Button) -> Option<NavIntent> {
        let found = self.nav.iter().find(|(b, _)| *b == button);
        found.map(|(_, intent)| *intent)
    }

    pub fn typing(&self, button: Button) -> Option<Typing> {
        let found = self.typing.iter().find(|(b, _)| *b == button);
        found.map(|(_, typing)| *typing)
    }

    /// What pressing `button` says to the keys.
    fn on_keys(&self, button: Button) -> Option<KeysIntent> {
        let press = |key| KeysIntent::Key { key, pressed: true };
        if let Some(direction) = direction_of(button) {
            return Some(KeysIntent::Move(direction));
        }
        match self.nav(button) {
            Some(NavIntent::Activate) => return Some(press(PadKey::Highlighted)),
            Some(NavIntent::Back) => return Some(KeysIntent::Back),
            _ => {}
        }
        Some(match self.typing(button)? {
            Typing::Press(key) => press(key),
            Typing::CaretLeft => KeysIntent::CaretLeft,
            Typing::CaretRight => KeysIntent::CaretRight,
        })
    }
}

/// The way a D-pad button moves.
pub(crate) fn direction_of(button: Button) -> Option<NavDirection> {
    match button {
        Button::DPadUp => Some(NavDirection::Up),
        Button::DPadDown => Some(NavDirection::Down),
        Button::DPadLeft => Some(NavDirection::Left),
        Button::DPadRight => Some(NavDirection::Right),
        _ => None,
    }
}

/// The way the stick at `x`, `y` means, having meant `was`: the axis it is
/// further along, and not the other until that is clearly further.
fn stick_direction(was: Option<NavDirection>, x: i16, y: i16) -> Option<NavDirection> {
    use NavDirection::{Down, Left, Right, Up};
    let (x, y) = (i32::from(x), i32::from(y));
    if let Some(was) = was {
        let (along, across) = match was {
            Up => (-y, x),
            Down => (y, x),
            Left => (-x, y),
            Right => (x, y),
        };
        if along >= STICK_OFF && across.abs() * 4 <= along * 5 {
            return Some(was);
        }
    }
    if x.abs().max(y.abs()) < STICK_ON {
        return None;
    }
    Some(match (x.abs() > y.abs(), x > 0, y > 0) {
        (true, true, _) => Right,
        (true, false, _) => Left,
        (false, _, true) => Down,
        (false, _, false) => Up,
    })
}

/// What to signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Out {
    Action(ShellAction),
    SendGuide(DeviceId),
    Nav(NavIntent),
    Keys(KeysIntent),
}

impl Out {
    /// As with keys, only what moves repeats while its button is held. A
    /// key of the on-screen keyboard repeats by itself.
    fn repeats(self) -> bool {
        matches!(
            self,
            Out::Nav(NavIntent::Move(_) | NavIntent::NextGroup | NavIntent::PreviousGroup)
                | Out::Keys(KeysIntent::Move(_) | KeysIntent::CaretLeft | KeysIntent::CaretRight)
        )
    }
}

/// Who hears the pads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Shell,
    /// The on-screen keyboard.
    Keys,
    App,
    /// The screen is off.
    Nobody,
}

/// What of a pad is held down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Button(Button),
    Stick,
}

#[derive(Debug)]
struct Pad {
    id: DeviceId,
    /// Guide is down.
    guide: bool,
    /// Another button was pressed since Guide was: letting go of it does
    /// nothing.
    chorded: bool,
    x: i16,
    y: i16,
    stick: Option<NavDirection>,
}

/// Something held that acts at `at`.
#[derive(Debug, Clone, Copy)]
struct Held {
    pad: DeviceId,
    control: Control,
    at: Instant,
    does: Out,
    /// Who had the pad.
    owner: Owner,
}

#[derive(Debug, Default)]
struct Adapter {
    bindings: PadBindings,
    pads: Vec<Pad>,
    /// The direction or group repeating: the last one pressed.
    repeat: Option<Held>,
    /// The action waiting for its button to be held long enough.
    hold: Option<Held>,
    /// The keys of the on-screen keyboard held down, by which button. They
    /// are let go of whoever has the pad by then.
    typing: Vec<(DeviceId, Button, PadKey)>,
}

impl Adapter {
    fn pad(&mut self, id: DeviceId) -> &mut Pad {
        let at = self.pads.iter().position(|p| p.id == id);
        let at = at.unwrap_or_else(|| {
            self.pads.push(Pad {
                id,
                guide: false,
                chorded: false,
                x: 0,
                y: 0,
                stick: None,
            });
            self.pads.len() - 1
        });
        &mut self.pads[at]
    }

    fn button(&mut self, e: &GamepadButton, owner: Owner, now: Instant) -> Option<Out> {
        if e.pressed {
            self.press(e.pad, e.button, owner, now)
        } else {
            self.release(e.pad, e.button, owner)
        }
    }

    fn press(&mut self, id: DeviceId, button: Button, owner: Owner, now: Instant) -> Option<Out> {
        if owner == Owner::Nobody {
            return None;
        }
        // Held for something else now.
        self.hold.take_if(|h| h.pad == id);
        let pad = self.pad(id);
        let guide = pad.guide;
        if button == Button::Guide {
            pad.guide = true;
            pad.chorded = false;
            self.repeat.take_if(|r| r.pad == id);
        } else if guide {
            pad.chorded = true;
        }
        let chord = Chord {
            guide: guide && button != Button::Guide,
            button,
        };
        let control = Control::Button(button);
        if let Some(does) = self.bindings.action(chord) {
            if does == Does::Action(ShellAction::CloseApp) {
                self.hold = Some(Held {
                    pad: id,
                    control,
                    at: now + HOLD,
                    does: Out::Action(ShellAction::CloseApp),
                    owner,
                });
                return None;
            }
            // Guide's waits: it may be the start of a chord.
            return (button != Button::Guide)
                .then(|| act(does, id, owner))
                .flatten();
        }
        if guide || button == Button::Guide {
            return None;
        }
        let does = match owner {
            Owner::Shell => Out::Nav(match direction_of(button) {
                Some(direction) => NavIntent::Move(direction),
                None => self.bindings.nav(button)?,
            }),
            Owner::Keys => Out::Keys(self.bindings.on_keys(button)?),
            Owner::App | Owner::Nobody => return None,
        };
        if let Out::Keys(KeysIntent::Key { key, .. }) = does {
            self.typing.push((id, button, key));
        }
        Some(self.start(id, control, does, owner, now))
    }

    fn release(&mut self, id: DeviceId, button: Button, owner: Owner) -> Option<Out> {
        let control = Control::Button(button);
        self.repeat.take_if(|r| r.pad == id && r.control == control);
        // Letting go of Guide ends a chord's hold too.
        self.hold
            .take_if(|h| h.pad == id && (h.control == control || button == Button::Guide));
        if button != Button::Guide {
            let held = |t: &(DeviceId, Button, PadKey)| (t.0, t.1) == (id, button);
            let at = self.typing.iter().position(held)?;
            return Some(let_go_of(self.typing.remove(at).2));
        }
        let pad = self.pad(id);
        let tapped = std::mem::take(&mut pad.guide) && !pad.chorded;
        if !tapped || owner == Owner::Nobody {
            return None;
        }
        self.bindings
            .action(Chord::alone(Button::Guide))
            .filter(|does| *does != Does::Action(ShellAction::CloseApp))
            .and_then(|does| act(does, id, owner))
    }

    /// The stick is followed whoever has the pad, so it means nothing new
    /// when that changes.
    fn axis(&mut self, e: &GamepadAxis, owner: Owner, now: Instant) -> Option<Out> {
        let pad = self.pad(e.pad);
        match e.axis {
            Axis::LeftX => pad.x = e.value,
            Axis::LeftY => pad.y = e.value,
            _ => return None,
        }
        let to = stick_direction(pad.stick, pad.x, pad.y);
        let guide = pad.guide;
        if std::mem::replace(&mut pad.stick, to) == to {
            return None;
        }
        self.repeat
            .take_if(|r| r.pad == e.pad && r.control == Control::Stick);
        let direction = to.filter(|_| !guide)?;
        let does = match owner {
            Owner::Shell => Out::Nav(NavIntent::Move(direction)),
            Owner::Keys => Out::Keys(KeysIntent::Move(direction)),
            Owner::App | Owner::Nobody => return None,
        };
        Some(self.start(e.pad, Control::Stick, does, owner, now))
    }

    /// `does` is done now, and again while `control` is held if it repeats.
    fn start(
        &mut self,
        pad: DeviceId,
        control: Control,
        does: Out,
        owner: Owner,
        now: Instant,
    ) -> Out {
        if does.repeats() {
            self.repeat = Some(Held {
                pad,
                control,
                at: now + REPEAT_DELAY,
                does,
                owner,
            });
        }
        does
    }

    /// When [`Adapter::due`] next has something to do.
    fn deadline(&self) -> Option<Instant> {
        let held = [&self.repeat, &self.hold];
        held.into_iter().flatten().map(|h| h.at).min()
    }

    /// What was held long enough by `now`. Late, it repeats once, not once
    /// for each it missed.
    fn due(&mut self, owner: Owner, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        // The pad changed hands: it must be pressed again.
        self.repeat.take_if(|r| r.owner != owner);
        if let Some(h) = self.hold.take_if(|h| h.at <= now) {
            out.push(h.does);
        }
        if let Some(r) = self.repeat.as_mut().filter(|r| r.at <= now) {
            r.at += REPEAT_INTERVAL;
            if r.at <= now {
                r.at = now + REPEAT_INTERVAL;
            }
            out.push(r.does);
        }
        out
    }

    /// Stop what is held from acting; pressed again, it does. Guide still
    /// counts: a chord that opens a screen may be followed by another.
    fn let_go(&mut self) {
        self.repeat = None;
        self.hold = None;
    }

    /// The screen went off: a Guide held through that goes nowhere, and no
    /// key stays down.
    fn rest(&mut self) -> Vec<Out> {
        self.let_go();
        for pad in &mut self.pads {
            pad.guide = false;
        }
        let typing = std::mem::take(&mut self.typing);
        typing.into_iter().map(|t| let_go_of(t.2)).collect()
    }

    /// Pad `id` is gone, letting go of nothing itself.
    fn forget(&mut self, id: DeviceId) -> Vec<Out> {
        self.repeat.take_if(|r| r.pad == id);
        self.hold.take_if(|h| h.pad == id);
        self.pads.retain(|p| p.id != id);
        let gone = self.typing.extract_if(.., |t| t.0 == id);
        gone.map(|t| let_go_of(t.2)).collect()
    }
}

/// What a chord on `pad` comes to.
fn act(does: Does, pad: DeviceId, owner: Owner) -> Option<Out> {
    match does {
        Does::Action(action) => Some(Out::Action(action)),
        Does::SendGuide => (owner == Owner::App).then_some(Out::SendGuide(pad)),
    }
}

fn let_go_of(key: PadKey) -> Out {
    Out::Keys(KeysIntent::Key {
        key,
        pressed: false,
    })
}

#[derive(Default)]
struct Gamepads {
    adapter: Adapter,
    /// The timers in flight, and when each fires. One no longer needed
    /// fires for nothing.
    timers: Vec<(Token, Instant)>,
}
impl Resource for Gamepads {}

/// Make `new` what the buttons do.
pub(crate) fn bind(app: &mut App, new: PadBindings) {
    if app.has_resource::<Gamepads>() {
        let mut pads = app.resource_mut::<Gamepads>();
        pads.adapter.let_go();
        pads.adapter.bindings = new;
    }
}

fn owner(app: &App) -> Owner {
    if is_dark(app) {
        Owner::Nobody
    } else if keys_take_pad(app) {
        Owner::Keys
    } else if app.resource::<KeyboardWindow>().0.is_some() {
        Owner::Shell
    } else {
        Owner::App
    }
}

/// Every output is off, as the compositor's rule for keys and touches.
fn is_dark(app: &App) -> bool {
    if !app.has_resource::<OutputPower>() {
        return false;
    }
    let power = app.resource::<OutputPower>();
    let outputs = app.resource::<Outputs>();
    let mut outputs = outputs.iter().peekable();
    outputs.peek().is_some() && outputs.all(|o| power.is_on(o) == Some(false))
}

/// Let the adapter at something, signal what comes of it, and wait for what
/// it holds.
fn feed(app: &mut App, f: impl FnOnce(&mut Adapter, Owner, Instant) -> Vec<Out>) {
    let owner = owner(app);
    let now = Instant::now();
    let out = f(&mut app.resource_mut::<Gamepads>().adapter, owner, now);
    arm(app, now);
    for out in out {
        match out {
            Out::Action(action) => app.signal(action),
            Out::SendGuide(pad) => app.signal(SendGuide { pad }),
            Out::Nav(intent) => {
                if intent == NavIntent::Activate && on_field(app) {
                    show_keyboard(app);
                }
                app.signal(intent)
            }
            Out::Keys(intent) => app.signal(intent),
        };
    }
}

/// The focus is on a text field, seen or not.
fn on_field(app: &App) -> bool {
    if !app.has_resource::<NavFocus>() {
        return false;
    }
    let window = app.resource::<KeyboardWindow>().0;
    window
        .and_then(|w| app.resource::<NavFocus>().focused(w))
        .is_some_and(|item| app.widget::<Input>(item).is_some_and(|i| !i.is_disabled()))
}

fn arm(app: &mut App, now: Instant) {
    let Some(at) = app.resource::<Gamepads>().adapter.deadline() else {
        return;
    };
    let (mut pads, mut ring) = app.query::<(ResMut<Gamepads>, ResMut<Ring>)>();
    if pads.timers.iter().all(|(_, t)| *t > at) {
        let token = ring.timeout(at.saturating_duration_since(now));
        pads.timers.push((token, at));
    }
}

fn on_button(app: &mut App, e: &GamepadButton) {
    if e.pressed {
        report_activity(app);
        note_pad_use(app);
    }
    feed(app, |a, owner, now| {
        a.button(e, owner, now).into_iter().collect()
    });
}

fn on_axis(app: &mut App, e: &GamepadAxis) {
    if i32::from(e.value).abs() > IN_USE {
        report_activity(app);
        note_pad_use(app);
    }
    feed(app, |a, owner, now| {
        a.axis(e, owner, now).into_iter().collect()
    });
}

fn on_timer(app: &mut App, e: &IoEvent) {
    {
        let (mut pads, mut ring) = app.query::<(ResMut<Gamepads>, ResMut<Ring>)>();
        let Some(i) = pads.timers.iter().position(|(t, _)| *t == e.token) else {
            return;
        };
        pads.timers.swap_remove(i);
        ring.finish(e.token);
    }
    feed(app, |a, owner, now| a.due(owner, now));
}

fn on_lost(app: &mut App, e: &GamepadLost) {
    feed(app, |a, _, _| a.forget(e.pad));
}

/// Say whose the pads are, once all that a turn changed is settled. With the
/// screen off they are ours, so that nothing hears them.
fn route(app: &mut App, _: &BeforeWait) {
    let route = match owner(app) {
        Owner::App => GamepadRoute::Apps,
        Owner::Shell | Owner::Keys | Owner::Nobody => GamepadRoute::Shell,
    };
    if *app.resource::<GamepadRoute>() != route {
        *app.resource_mut::<GamepadRoute>() = route;
    }
}

fn on_keyboard_window(app: &mut App, _: &OnChanged<KeyboardWindow>) {
    app.resource_mut::<Gamepads>().adapter.let_go();
}

fn on_output_power(app: &mut App, _: &OutputPowerChanged) {
    if is_dark(app) {
        feed(app, |a, _, _| a.rest());
    }
}

#[cfg(test)]
pub(crate) fn bound(app: &App) -> PadBindings {
    app.resource::<Gamepads>().adapter.bindings.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use NavDirection::{Down, Right};
    use Owner::{App as InApp, Keys, Nobody, Shell};

    const A: DeviceId = DeviceId(1);
    const B: DeviceId = DeviceId(2);
    const HOME: Out = Out::Action(ShellAction::Home);
    const DRAWER: Out = Out::Action(ShellAction::Drawer);
    const CLOSE: Out = Out::Action(ShellAction::CloseApp);

    fn moved(direction: NavDirection) -> Out {
        Out::Nav(NavIntent::Move(direction))
    }

    fn bindings() -> PadBindings {
        let guide = |button| Chord {
            guide: true,
            button,
        };
        PadBindings {
            actions: vec![
                (Chord::alone(Button::Guide), Does::Action(ShellAction::Home)),
                (guide(Button::South), Does::Action(ShellAction::Drawer)),
                (guide(Button::East), Does::Action(ShellAction::CloseApp)),
                (
                    Chord::alone(Button::Paddle1),
                    Does::Action(ShellAction::Recents),
                ),
                (guide(Button::Start), Does::SendGuide),
            ],
            nav: vec![
                (Button::South, NavIntent::Activate),
                (Button::East, NavIntent::Back),
                (Button::RightShoulder, NavIntent::NextGroup),
            ],
            typing: vec![
                (Button::West, Typing::Press(PadKey::Backspace)),
                (Button::RightShoulder, Typing::CaretRight),
                // Never reached: East goes back.
                (Button::East, Typing::Press(PadKey::Space)),
            ],
        }
    }

    /// An adapter and its clock, in ms.
    struct Rig {
        a: Adapter,
        start: Instant,
        ms: u64,
        owner: Owner,
    }

    impl Rig {
        fn new(owner: Owner) -> Self {
            let a = Adapter {
                bindings: bindings(),
                ..Adapter::default()
            };
            Rig {
                a,
                start: Instant::now(),
                ms: 0,
                owner,
            }
        }

        fn now(&self) -> Instant {
            self.start + Duration::from_millis(self.ms)
        }

        fn on(&mut self, pad: DeviceId, button: Button, pressed: bool) -> Option<Out> {
            let e = GamepadButton {
                pad,
                button,
                pressed,
            };
            let now = self.now();
            self.a.button(&e, self.owner, now)
        }

        fn down(&mut self, button: Button) -> Option<Out> {
            self.on(A, button, true)
        }

        fn up(&mut self, button: Button) -> Option<Out> {
            self.on(A, button, false)
        }

        fn stick(&mut self, axis: Axis, percent: i32) -> Option<Out> {
            let value = (i32::from(i16::MAX) * percent / 100) as i16;
            let e = GamepadAxis {
                pad: A,
                axis,
                value,
            };
            let now = self.now();
            self.a.axis(&e, self.owner, now)
        }

        /// Let `ms` pass, with a timer for every deadline.
        fn wait(&mut self, ms: u64) -> Vec<Out> {
            let end = self.ms + ms;
            let mut out = Vec::new();
            while let Some(at) = self.a.deadline() {
                let at = at.duration_since(self.start).as_millis() as u64;
                if at > end {
                    break;
                }
                self.ms = at;
                out.extend(self.a.due(self.owner, self.now()));
            }
            self.ms = end;
            out
        }
    }

    #[test]
    fn guide_alone_acts_when_let_go_of_over_an_app_too() {
        for owner in [Shell, InApp] {
            let mut r = Rig::new(owner);
            assert_eq!(r.down(Button::Guide), None);
            assert_eq!(r.up(Button::Guide), Some(HOME));
        }
    }

    #[test]
    fn a_chord_acts_once_and_guide_then_does_nothing() {
        for owner in [Shell, InApp] {
            let mut r = Rig::new(owner);
            r.down(Button::Guide);
            assert_eq!(r.down(Button::South), Some(DRAWER));
            assert_eq!(r.up(Button::South), None);
            // Its screen took the keyboard; Guide is still down.
            r.a.let_go();
            assert_eq!(r.down(Button::South), Some(DRAWER));
            assert_eq!(r.up(Button::Guide), None);
            // Unbound, it is a chord all the same, and doesn't navigate.
            r.down(Button::Guide);
            assert_eq!(r.down(Button::RightShoulder), None);
            assert_eq!(r.down(Button::DPadDown), None);
            assert_eq!(r.stick(Axis::LeftY, 100), None);
            assert_eq!(r.up(Button::Guide), None);
            assert_eq!(r.wait(5000), []);
        }
    }

    #[test]
    fn guide_is_sent_to_an_app_only() {
        let mut r = Rig::new(InApp);
        r.down(Button::Guide);
        assert_eq!(r.down(Button::Start), Some(Out::SendGuide(A)));
        assert_eq!(r.up(Button::Start), None);
        assert_eq!(r.up(Button::Guide), None);
        for owner in [Shell, Keys] {
            r.owner = owner;
            r.down(Button::Guide);
            assert_eq!(r.down(Button::Start), None);
            assert_eq!(r.up(Button::Guide), None);
        }
        // By itself, in place of going home.
        r.owner = InApp;
        r.a.bindings.actions[0].1 = Does::SendGuide;
        assert_eq!(r.down(Button::Guide), None);
        assert_eq!(r.up(Button::Guide), Some(Out::SendGuide(A)));
    }

    #[test]
    fn closing_an_app_takes_a_hold() {
        let mut r = Rig::new(InApp);
        let start = |r: &mut Rig| {
            r.down(Button::Guide);
            assert_eq!(r.down(Button::East), None);
            assert_eq!(r.wait(999), []);
        };
        start(&mut r);
        assert_eq!(r.wait(1), [CLOSE]);
        assert_eq!(r.wait(5000), [], "once");
        r.up(Button::East);
        r.up(Button::Guide);
        for let_go in [Button::East, Button::Guide] {
            start(&mut r);
            assert_eq!(r.up(let_go), None);
            assert_eq!(r.wait(5000), [], "{let_go:?} let go of");
            r.up(Button::East);
            r.up(Button::Guide);
        }
        start(&mut r);
        assert_eq!(r.down(Button::South), Some(DRAWER));
        assert_eq!(r.wait(5000), [], "another button");
    }

    #[test]
    fn the_app_keeps_every_button_but_an_actions() {
        let mut r = Rig::new(InApp);
        for button in [Button::South, Button::DPadDown, Button::RightShoulder] {
            assert_eq!(r.down(button), None, "{button:?}");
        }
        assert_eq!(r.stick(Axis::LeftX, 100), None);
        assert_eq!(r.wait(5000), []);
        let recents = Out::Action(ShellAction::Recents);
        assert_eq!(r.down(Button::Paddle1), Some(recents));
    }

    #[test]
    fn a_held_direction_repeats_and_the_last_one_wins() {
        let mut r = Rig::new(Shell);
        assert_eq!(r.down(Button::DPadDown), Some(moved(Down)));
        assert_eq!(r.wait(399), []);
        assert_eq!(r.wait(1), [moved(Down)]);
        assert_eq!(r.wait(240), [moved(Down), moved(Down)]);
        assert_eq!(r.down(Button::DPadRight), Some(moved(Right)));
        assert_eq!(r.wait(400), [moved(Right)]);
        r.up(Button::DPadDown);
        assert_eq!(r.wait(120), [moved(Right)]);
        r.up(Button::DPadRight);
        assert_eq!(r.wait(5000), []);
        // What activates doesn't.
        assert_eq!(r.down(Button::South), Some(Out::Nav(NavIntent::Activate)));
        assert_eq!(r.wait(5000), []);
    }

    #[test]
    fn a_late_timer_repeats_once() {
        let mut r = Rig::new(Shell);
        r.down(Button::DPadDown);
        r.ms = 3000;
        assert_eq!(r.a.due(Shell, r.now()), [moved(Down)]);
        assert_eq!(r.a.due(Shell, r.now()), []);
    }

    #[test]
    fn the_stick_moves_once_past_halfway_and_not_for_a_wobble() {
        let mut r = Rig::new(Shell);
        assert_eq!(r.stick(Axis::LeftX, 45), None);
        assert_eq!(r.stick(Axis::LeftX, 55), Some(moved(Right)));
        for wobble in [45, 52, 40, 100] {
            assert_eq!(r.stick(Axis::LeftX, wobble), None);
        }
        // Rolled round: the diagonal is still Right.
        assert_eq!(r.stick(Axis::LeftY, 100), None);
        assert_eq!(r.stick(Axis::LeftX, 70), Some(moved(Down)));
        assert_eq!(r.stick(Axis::LeftX, 0), None);
        assert_eq!(r.wait(400), [moved(Down)]);
        assert_eq!(r.stick(Axis::LeftY, 30), None);
        assert_eq!(r.wait(5000), []);
        assert_eq!(r.stick(Axis::LeftY, -100), Some(moved(NavDirection::Up)));
        assert_eq!(r.stick(Axis::RightX, 100), None, "only the left one");
    }

    #[test]
    fn what_is_held_as_the_keyboard_moves_must_be_pressed_again() {
        let mut r = Rig::new(Shell);
        r.down(Button::DPadDown);
        r.stick(Axis::LeftX, 100);
        r.a.let_go();
        assert_eq!(r.wait(5000), []);
        assert_eq!(r.stick(Axis::LeftX, 90), None);
        r.stick(Axis::LeftX, 0);
        assert_eq!(r.stick(Axis::LeftX, 90), Some(moved(Right)));
        // Pushed in the app, it is no move in the screen that opens.
        r.stick(Axis::LeftX, 0);
        r.owner = InApp;
        r.stick(Axis::LeftX, 100);
        r.owner = Shell;
        assert_eq!(r.stick(Axis::LeftX, 95), None);
    }

    #[test]
    fn nothing_happens_in_the_dark_nor_from_what_was_held_in_it() {
        let mut r = Rig::new(Shell);
        r.down(Button::Guide);
        r.a.rest();
        r.owner = Nobody;
        assert_eq!(r.up(Button::Guide), None);
        for button in [Button::Guide, Button::South, Button::DPadDown] {
            assert_eq!(r.down(button), None, "{button:?}");
        }
        assert_eq!(r.stick(Axis::LeftX, 100), None);
        r.owner = Shell;
        assert_eq!(r.up(Button::Guide), None);
        assert_eq!(r.wait(5000), []);
    }

    #[test]
    fn pads_are_told_apart_and_an_unplugged_one_lets_go() {
        let mut r = Rig::new(Shell);
        r.on(A, Button::Guide, true);
        let activate = Some(Out::Nav(NavIntent::Activate));
        assert_eq!(r.on(B, Button::South, true), activate);
        assert_eq!(r.on(A, Button::Guide, false), Some(HOME));
        r.on(A, Button::DPadDown, true);
        r.a.forget(B);
        assert_eq!(r.wait(400), [moved(Down)]);
        r.a.forget(A);
        assert_eq!(r.wait(5000), []);
        r.on(A, Button::Guide, true);
        r.a.forget(A);
        assert_eq!(r.on(A, Button::Guide, false), None);
    }

    fn key(key: PadKey, pressed: bool) -> Option<Out> {
        Some(Out::Keys(KeysIntent::Key { key, pressed }))
    }

    #[test]
    fn the_keys_hear_presses_and_what_is_let_go_of() {
        use PadKey::{Backspace, Highlighted};
        let mut r = Rig::new(Keys);
        assert_eq!(r.down(Button::South), key(Highlighted, true));
        assert_eq!(r.up(Button::South), key(Highlighted, false));
        assert_eq!(r.down(Button::West), key(Backspace, true));
        assert_eq!(r.wait(5000), [], "the key repeats by itself");
        // It hid the keys, say: let go of all the same, and once.
        r.owner = Shell;
        assert_eq!(r.up(Button::West), key(Backspace, false));
        assert_eq!(r.up(Button::West), None);
        assert_eq!(r.down(Button::West), None, "the shell has no use for it");
        assert_eq!(r.up(Button::West), None);

        r.owner = Keys;
        assert_eq!(r.down(Button::East), Some(Out::Keys(KeysIntent::Back)));
        assert_eq!(r.up(Button::East), None);
        let right = Out::Keys(KeysIntent::CaretRight);
        assert_eq!(r.down(Button::RightShoulder), Some(right));
        assert_eq!(r.wait(400), [right]);
        r.up(Button::RightShoulder);
        let down = Out::Keys(KeysIntent::Move(Down));
        assert_eq!(r.stick(Axis::LeftY, 100), Some(down));
        assert_eq!(r.wait(400), [down]);
        r.stick(Axis::LeftY, 0);
        // Chords go over them.
        r.down(Button::Guide);
        assert_eq!(r.down(Button::South), Some(DRAWER));
        assert_eq!(r.up(Button::South), None);
    }

    #[test]
    fn a_direction_held_as_the_pad_changes_hands_must_be_pressed_again() {
        let mut r = Rig::new(Shell);
        r.down(Button::DPadUp);
        // Onto a text field, whose keys came up.
        r.owner = Keys;
        assert_eq!(r.wait(5000), []);
        r.owner = Shell;
        assert_eq!(r.wait(5000), []);
    }

    #[test]
    fn no_key_stays_down_in_the_dark_or_unplugged() {
        let down = |r: &mut Rig| assert!(r.on(A, Button::West, true).is_some());
        let mut r = Rig::new(Keys);
        let up: Vec<Out> = key(PadKey::Backspace, false).into_iter().collect();
        down(&mut r);
        assert_eq!(r.a.rest(), up);
        assert_eq!(r.up(Button::West), None);
        down(&mut r);
        assert_eq!(r.a.forget(B), []);
        assert_eq!(r.a.forget(A), up);
    }

    #[derive(Default)]
    struct Heard(Vec<NavIntent>);
    impl Resource for Heard {}

    /// Through the app: the keyboard's window decides, and a timer repeats.
    #[test]
    fn a_held_direction_repeats_in_the_window_with_the_keyboard() {
        let mut app = App::new();
        app.add_module(RingModule::default())
            .init_resource::<KeyboardWindow>()
            .init_resource::<KeyboardFocus>()
            .init_resource::<Heard>()
            .init_resource::<Gamepads>()
            .system(on_button)
            .system(on_timer)
            .system(on_keyboard_window)
            .system(|app: &mut App, i: &NavIntent| app.resource_mut::<Heard>().0.push(*i));
        let press = GamepadButton {
            pad: A,
            button: Button::DPadDown,
            pressed: true,
        };
        app.signal(press);
        app.tick();
        assert!(app.resource::<Heard>().0.is_empty(), "an app's");

        app.resource_mut::<KeyboardWindow>().0 = Some(app.root());
        app.tick();
        app.signal(press);
        app.tick();
        assert_eq!(app.resource::<Heard>().0.len(), 1);
        while app.resource::<Heard>().0.len() < 3 {
            Ring::turn(&mut app);
            app.tick();
        }
        app.resource_mut::<KeyboardWindow>().0 = None;
        app.tick();
        Ring::turn(&mut app);
        app.tick();
        assert_eq!(app.resource::<Heard>().0.len(), 3);
    }

    #[test]
    fn the_pads_go_to_whoever_has_the_keyboard() {
        let mut app = App::new();
        app.add_module(RingModule::default())
            .init_resource::<KeyboardWindow>()
            .init_resource::<KeyboardFocus>()
            .init_resource::<GamepadRoute>()
            .system(route);
        let window = app.root();
        for (has_it, to) in [
            (None, GamepadRoute::Apps),
            (Some(window), GamepadRoute::Shell),
            (None, GamepadRoute::Apps),
        ] {
            app.resource_mut::<KeyboardWindow>().0 = has_it;
            app.signal(BeforeWait);
            app.tick();
            assert_eq!(*app.resource::<GamepadRoute>(), to);
        }
    }
}
