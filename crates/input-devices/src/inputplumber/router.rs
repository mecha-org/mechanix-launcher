//! What InputPlumber's pads hold and which mode each should be in. Pure: it
//! is told what the bus says, and answers with what to raise and to set.
//!
//! - A pad is diverted to us while the shell has the pads, or while anything
//!   heard from it is held: back with the app any sooner, the app would get
//!   the release, or a trigger halfway through one.
//! - Guide diverts its pad by itself. So a press heard from a pad left to the
//!   apps means that its mode is no longer what was set.
//! - One change of mode at a time for each pad: InputPlumber may carry out
//!   two in either order.
//! - A Guide for the app is sent once the pad is the app's again: before
//!   that it would come to us.
//! - The apps' pad is changed by naming every device that InputPlumber should
//!   emulate for this one, so only with what it emulates now known.
//! - A pad that loses a source lets go of everything, as InputPlumber
//!   doesn't say so: pulled out with Guide held, it would stay diverted.

use crate::types::{Button, DeviceId, EmulatedPad, GamepadRoute};

/// InputPlumber's `InterceptMode`, those we set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// All to the apps, but for Guide, which comes to us and diverts the pad.
    Pass = 1,
    /// The gamepad's to us. Not `ALL` (2), which takes the volume keys of
    /// some handhelds too.
    GamepadOnly = 3,
}

/// One composite device, as the bus has it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Report {
    pub path: String,
    /// The device nodes it reads.
    pub sources: Vec<String>,
    /// The objects its events come from.
    pub events: Vec<String>,
    pub mode: Option<u32>,
    pub targets: Option<Targets>,
}

/// What InputPlumber emulates for a composite device, by its names for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Targets {
    pub pad: String,
    /// A keyboard for the volume keys, a mouse.
    pub others: Vec<String>,
}

impl Targets {
    /// All to ask for, to have `want` for the pad.
    fn change_to(self, want: EmulatedPad) -> Option<Vec<String>> {
        let name = match want {
            EmulatedPad::AsShipped => return None,
            EmulatedPad::XboxElite => "xbox-elite",
            EmulatedPad::DualSense => "ds5",
        };
        let all = std::iter::once(name.to_owned()).chain(self.others);
        (self.pad != name).then(|| all.collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Out {
    Button(DeviceId, Button, bool),
    /// It holds nothing any more.
    Lost(DeviceId),
    /// Set this composite device's mode, then say [`Router::set_done`].
    Set(String, Mode),
    /// Press Guide for the app on this composite device.
    SendGuide(String),
    /// Have this composite device emulate these, and no others.
    Emulate(String, Vec<String>),
}

#[derive(Debug)]
struct Pad {
    id: DeviceId,
    path: String,
    sources: Vec<String>,
    events: Vec<String>,
    held: Vec<Button>,
    /// The mode it is in, or will be once `setting` is done; `None` for
    /// one we don't set, or don't know.
    mode: Option<Mode>,
    setting: bool,
    /// A Guide for the app waits for the pad to be the app's.
    guide: bool,
    /// `None` while not known for sure.
    targets: Option<Targets>,
}

impl Pad {
    /// What it takes for its mode to be right.
    fn settle(&mut self, route: GamepadRoute) -> Option<Out> {
        let want = if route == GamepadRoute::Shell || !self.held.is_empty() {
            Mode::GamepadOnly
        } else {
            Mode::Pass
        };
        if route == GamepadRoute::Shell {
            self.guide = false;
        }
        if self.setting {
            return None;
        }
        if self.mode == Some(want) {
            let send = want == Mode::Pass && std::mem::take(&mut self.guide);
            return send.then(|| Out::SendGuide(self.path.clone()));
        }
        self.mode = Some(want);
        self.setting = true;
        Some(Out::Set(self.path.clone(), want))
    }

    fn read_from(&mut self, sources: Vec<String>) -> Option<Out> {
        let lost = self.sources.iter().any(|s| !sources.contains(s));
        self.sources = sources;
        lost.then(|| self.let_go())
    }

    fn let_go(&mut self) -> Out {
        self.held.clear();
        self.guide = false;
        Out::Lost(self.id)
    }

    /// Asked for once: what it emulates is out of date from then on.
    fn emulate(&mut self, want: EmulatedPad) -> Option<Out> {
        let all = self.targets.clone()?.change_to(want)?;
        self.targets = None;
        Some(Out::Emulate(self.path.clone(), all))
    }
}

#[derive(Debug, Default)]
pub(super) struct Router {
    route: GamepadRoute,
    emulated: EmulatedPad,
    pads: Vec<Pad>,
}

impl Router {
    /// Every device node read by InputPlumber.
    pub fn sources(&self) -> impl Iterator<Item = &str> {
        self.pads
            .iter()
            .flat_map(|p| p.sources.iter().map(String::as_str))
    }

    /// Every pad lets go of what it holds: some releases may have been missed.
    pub fn let_go(&mut self) -> Vec<Out> {
        let holding = self.pads.iter_mut().filter(|p| !p.held.is_empty());
        holding.map(Pad::let_go).collect()
    }

    pub fn set_emulated(&mut self, pad: EmulatedPad) -> Vec<Out> {
        self.emulated = pad;
        self.pads
            .iter_mut()
            .filter_map(|p| p.emulate(pad))
            .collect()
    }

    pub fn send_guide(&mut self, id: DeviceId) -> Vec<Out> {
        let route = self.route;
        let Some(pad) = self.pads.iter_mut().find(|p| p.id == id) else {
            return Vec::new();
        };
        pad.guide = true;
        pad.settle(route).into_iter().collect()
    }

    pub fn set_route(&mut self, route: GamepadRoute) -> Vec<Out> {
        self.route = route;
        self.pads
            .iter_mut()
            .filter_map(|p| p.settle(route))
            .collect()
    }

    /// These are all there are. `new_id` names the ones not seen before.
    pub fn report(
        &mut self,
        reports: Vec<Report>,
        mut new_id: impl FnMut() -> DeviceId,
    ) -> Vec<Out> {
        let gone = |p: &mut Pad| !reports.iter().any(|r| r.path == p.path);
        let mut out: Vec<Out> = self
            .pads
            .extract_if(.., gone)
            .map(|p| Out::Lost(p.id))
            .collect();
        for r in reports {
            let at = self.pads.iter().position(|p| p.path == r.path);
            let at = at.unwrap_or_else(|| {
                self.pads.push(Pad {
                    id: new_id(),
                    path: r.path,
                    sources: Vec::new(),
                    events: Vec::new(),
                    held: Vec::new(),
                    mode: None,
                    setting: false,
                    guide: false,
                    targets: None,
                });
                self.pads.len() - 1
            });
            let pad = &mut self.pads[at];
            pad.events = r.events;
            pad.targets = r.targets;
            if !pad.setting {
                pad.mode = match r.mode {
                    Some(1) => Some(Mode::Pass),
                    Some(3) => Some(Mode::GamepadOnly),
                    _ => None,
                };
            }
            out.extend(pad.read_from(r.sources));
            out.extend(pad.settle(self.route));
            out.extend(pad.emulate(self.emulated));
        }
        out
    }

    /// The composite device at `path` now reads `sources`.
    pub fn sources_changed(&mut self, path: &str, sources: Vec<String>) -> Vec<Out> {
        let route = self.route;
        let Some(pad) = self.pads.iter_mut().find(|p| p.path == path) else {
            return Vec::new();
        };
        let lost = pad.read_from(sources);
        lost.into_iter().chain(pad.settle(route)).collect()
    }

    /// The object at `from` says that `button` went down or up.
    pub fn heard(&mut self, from: &str, button: Button, pressed: bool) -> Vec<Out> {
        let route = self.route;
        let pad = self
            .pads
            .iter_mut()
            .find(|p| p.events.iter().any(|e| e == from));
        let Some(pad) = pad else {
            return Vec::new();
        };
        let held = pad.held.iter().position(|b| *b == button);
        match (held, pressed) {
            (None, true) => pad.held.push(button),
            (Some(at), false) => {
                pad.held.swap_remove(at);
            }
            // The stick and the D-pad say the same; a release may be of a
            // press from before the pad was ours.
            _ => return Vec::new(),
        }
        if pressed && pad.mode == Some(Mode::Pass) {
            pad.mode = None;
        }
        let heard = Out::Button(pad.id, button, pressed);
        std::iter::once(heard).chain(pad.settle(route)).collect()
    }

    /// The mode asked for `path` was set, or couldn't be. It isn't tried
    /// again by itself.
    pub fn set_done(&mut self, path: &str) -> Vec<Out> {
        let route = self.route;
        let Some(pad) = self.pads.iter_mut().find(|p| p.path == path) else {
            return Vec::new();
        };
        pad.setting = false;
        pad.settle(route).into_iter().collect()
    }
}

/// The button an `InputEvent` is about. The names are InputPlumber's
/// `Action`s. Its "North" (`ui_context`) is the left button, Xbox X.
pub(super) fn button(event: &str) -> Option<Button> {
    Some(match event {
        "ui_accept" => Button::South,
        "ui_back" => Button::East,
        "ui_context" => Button::West,
        "ui_action" => Button::North,
        "ui_select" => Button::Select,
        "ui_option" => Button::Start,
        "ui_guide" => Button::Guide,
        "ui_l1" => Button::LeftShoulder,
        "ui_l2" => Button::LeftTrigger,
        "ui_l3" => Button::LeftStick,
        "ui_r1" => Button::RightShoulder,
        "ui_r2" => Button::RightTrigger,
        "ui_r3" => Button::RightStick,
        "ui_up" => Button::DPadUp,
        "ui_down" => Button::DPadDown,
        "ui_left" => Button::DPadLeft,
        "ui_right" => Button::DPadRight,
        "ui_screenshot" => Button::Misc1,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Button::{Guide, South};
    use GamepadRoute::{Apps, Shell};

    const A: DeviceId = DeviceId(1);
    const B: DeviceId = DeviceId(2);

    fn pad(n: u32, mode: u32) -> Report {
        Report {
            path: format!("/c{n}"),
            sources: vec![format!("/dev/input/event{n}")],
            events: vec![format!("/dbus{n}")],
            mode: Some(mode),
            targets: None,
        }
    }

    fn set(n: u32, mode: Mode) -> Out {
        Out::Set(format!("/c{n}"), mode)
    }

    fn report(r: &mut Router, pads: Vec<Report>) -> Vec<Out> {
        let mut last = r.pads.iter().map(|p| p.id.0).max().unwrap_or(0);
        r.report(pads, || {
            last += 1;
            DeviceId(last)
        })
    }

    /// Two pads left to the apps.
    fn over_an_app() -> Router {
        let mut r = Router::default();
        assert_eq!(report(&mut r, vec![pad(0, 1), pad(1, 1)]), []);
        r
    }

    #[test]
    fn a_chord_over_an_app_diverts_its_pad_until_all_is_let_go_of() {
        let mut r = over_an_app();
        assert_eq!(
            r.heard("/dbus0", Guide, true),
            [Out::Button(A, Guide, true), set(0, Mode::GamepadOnly)]
        );
        assert_eq!(r.set_done("/c0"), []);
        assert_eq!(
            r.heard("/dbus0", South, true),
            [Out::Button(A, South, true)]
        );
        assert_eq!(
            r.heard("/dbus0", Guide, false),
            [Out::Button(A, Guide, false)]
        );
        assert_eq!(
            r.heard("/dbus0", South, false),
            [Out::Button(A, South, false), set(0, Mode::Pass)]
        );
    }

    #[test]
    fn the_shell_has_every_pad_and_gives_each_back_once_let_go_of() {
        let mut r = over_an_app();
        let ours = [set(0, Mode::GamepadOnly), set(1, Mode::GamepadOnly)];
        assert_eq!(r.set_route(Shell), ours);
        assert_eq!(r.set_done("/c0"), []);
        assert_eq!(r.set_done("/c1"), []);
        r.heard("/dbus1", South, true);
        assert_eq!(r.set_route(Apps), [set(0, Mode::Pass)]);
        assert_eq!(
            r.heard("/dbus1", South, false),
            [Out::Button(B, South, false), set(1, Mode::Pass)]
        );
    }

    #[test]
    fn a_tap_waits_for_one_mode_before_the_next() {
        let mut r = over_an_app();
        r.heard("/dbus0", Guide, true);
        assert_eq!(
            r.heard("/dbus0", Guide, false),
            [Out::Button(A, Guide, false)]
        );
        assert_eq!(r.set_done("/c0"), [set(0, Mode::Pass)]);
        // Tapped again before that is done: it diverted itself, and what is
        // under way may have come before.
        r.heard("/dbus0", Guide, true);
        r.heard("/dbus0", Guide, false);
        assert_eq!(r.set_done("/c0"), [set(0, Mode::Pass)]);
        assert_eq!(r.set_done("/c0"), []);
    }

    #[test]
    fn a_mode_left_behind_is_put_right() {
        let mut r = Router::default();
        assert_eq!(
            report(&mut r, vec![pad(0, 2), pad(1, 0)]),
            [set(0, Mode::Pass), set(1, Mode::Pass)]
        );
    }

    #[test]
    fn a_pad_pulled_out_lets_go() {
        let mut r = over_an_app();
        r.heard("/dbus0", Guide, true);
        r.set_done("/c0");
        assert_eq!(
            r.sources_changed("/c0", vec![]),
            [Out::Lost(A), set(0, Mode::Pass)]
        );
        // Its device may live on, and the pad return to it.
        assert_eq!(r.sources_changed("/c0", pad(0, 1).sources), []);
        assert_eq!(r.heard("/dbus0", Guide, false), []);
        // Or go with it.
        assert_eq!(report(&mut r, vec![pad(1, 1)]), [Out::Lost(A)]);
        assert_eq!(r.sources().collect::<Vec<_>>(), ["/dev/input/event1"]);
    }

    #[test]
    fn a_guide_for_the_app_waits_until_the_pad_is_the_apps() {
        let guide = || Out::SendGuide("/c0".into());
        let mut r = over_an_app();
        r.heard("/dbus0", Guide, true);
        r.heard("/dbus0", Button::RightShoulder, true);
        assert_eq!(r.send_guide(A), []);
        assert_eq!(r.set_done("/c0"), []);
        r.heard("/dbus0", Guide, false);
        assert_eq!(
            r.heard("/dbus0", Button::RightShoulder, false).last(),
            Some(&set(0, Mode::Pass))
        );
        assert_eq!(r.set_done("/c0"), [guide()]);
        assert_eq!(r.set_done("/c0"), [], "once");
        // Nothing held: at once. Not one of ours: the app heard it.
        assert_eq!(r.send_guide(A), [guide()]);
        assert_eq!(r.send_guide(DeviceId(9)), []);
    }

    #[test]
    fn a_guide_for_the_app_is_dropped_if_the_shell_comes_or_the_pad_goes() {
        let waiting = || {
            let mut r = over_an_app();
            r.heard("/dbus0", Guide, true);
            r.set_done("/c0");
            assert_eq!(r.send_guide(A), []);
            r
        };
        let mut r = waiting();
        r.set_route(Shell);
        r.set_route(Apps);
        r.heard("/dbus0", Guide, false);
        assert_eq!(r.set_done("/c0"), []);
        let mut r = waiting();
        r.sources_changed("/c0", vec![]);
        assert_eq!(r.set_done("/c0"), []);
    }

    #[test]
    fn only_the_gamepad_among_the_targets_is_replaced() {
        let with = |n, pad: Option<&str>| Report {
            targets: pad.map(|pad| Targets {
                pad: pad.into(),
                others: vec!["keyboard".into()],
            }),
            ..self::pad(n, 1)
        };
        let to =
            |n: u32, pad: &str| Out::Emulate(format!("/c{n}"), vec![pad.into(), "keyboard".into()]);
        let mut r = Router::default();
        // Not until there is a setting, nor until what it has is known.
        let shipped = || vec![with(0, Some("xb360")), with(1, None)];
        assert_eq!(report(&mut r, shipped()), []);
        assert_eq!(
            r.set_emulated(EmulatedPad::XboxElite),
            [to(0, "xbox-elite")]
        );
        assert_eq!(r.set_emulated(EmulatedPad::DualSense), []);
        let settled = vec![with(0, Some("xbox-elite")), with(1, Some("ds5"))];
        assert_eq!(report(&mut r, settled), [to(0, "ds5")]);
    }

    #[test]
    fn a_stick_and_a_dpad_are_one_press() {
        let mut r = over_an_app();
        assert_eq!(r.heard("/dbus0", Button::DPadUp, true).len(), 2);
        assert_eq!(r.heard("/dbus0", Button::DPadUp, true), []);
        assert_eq!(r.heard("/elsewhere", South, true), []);
    }
}
