//! One pad's bindings on its own codes: what each key, axis and hat
//! drives, and the buttons and axes that come of its events.
//!
//! [`Bindings::kernel`] is the kernel's gamepad layout
//! (`Documentation/input/gamepad.rst`), which the in-kernel drivers follow:
//! sticks on `ABS_X`/`Y` and `ABS_RX`/`RY`, analog triggers on `ABS_Z`/`RZ`
//! (xpad, hid-playstation) or `ABS_HAT2Y`/`X` (the document's). xpad has X on
//! `BTN_NORTH`, so X and Y come swapped by it.
//!
//! - An axis's value is its range over -32768 to 32767.
//! - An axis drives a button past the middle of its bound range.
//! - It drives an axis scaled from its bound range to the output's (a
//!   stick's whole range or a half of it, a trigger's 0 to 32767), and
//!   outside it, 0. A key or hat drives an axis to the far end of the
//!   output's range, and back to its near end.
//! - What several bindings drive into one axis is summed.

use crate::types::{Axis, Button};

const ABS_HAT0X: u16 = 0x10;
const ABS_HAT3Y: u16 = 0x17;
/// The key whose presence puts a pad on the kernel's layout.
const BTN_SOUTH: u16 = 0x130;
/// The whole range of a stick, and of an axis read.
pub(super) const FULL: (i32, i32) = (-32768, 32767);
const AXES: [Axis; 6] = [
    Axis::LeftX,
    Axis::LeftY,
    Axis::RightX,
    Axis::RightY,
    Axis::LeftTrigger,
    Axis::RightTrigger,
];

/// What drives a binding, on the device's codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Key(u16),
    /// The axis's value over its `min`..`max`, bound in `from`..`to`.
    Axis {
        code: u16,
        min: i32,
        max: i32,
        from: i32,
        to: i32,
    },
    /// Hat number (0 for `ABS_HAT0X`/`Y`), with its direction bits:
    /// 1 up, 2 right, 4 down, 8 left.
    Hat {
        hat: u8,
        mask: u8,
    },
}

/// What a binding drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Button(Button),
    /// Over `from`..`to` of -32768 to 32767.
    Axis {
        axis: Axis,
        from: i32,
        to: i32,
    },
}

/// What a source says now.
#[derive(Debug, Clone, Copy)]
enum Level {
    Active(bool),
    /// An axis's, over -32768 to 32767.
    Value(i32),
}

/// What came of an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    Button(Button, bool),
    Axis(Axis, i16),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Bindings {
    list: Vec<(Source, Target)>,
    /// Each binding's last state: 0 or 1 for a button, what it drives
    /// into its axis.
    state: Vec<i32>,
    /// Each axis's last value, by [`AXES`] index.
    axes: [i32; 6],
    /// Each hat's X and Y.
    hats: [[i32; 2]; 4],
}

impl Bindings {
    pub(super) fn new(list: Vec<(Source, Target)>) -> Self {
        Bindings {
            state: vec![0; list.len()],
            list,
            axes: [0; 6],
            hats: [[0; 2]; 4],
        }
    }

    /// The kernel's layout, for a pad whose axes range as `range` says.
    pub(crate) fn kernel(range: impl Fn(u16) -> Option<(i32, i32)>) -> Self {
        use Button as B;
        let keys = [
            (0x130, B::South),
            (0x131, B::East),
            (0x133, B::North),
            (0x134, B::West),
            (0x136, B::LeftShoulder),
            (0x137, B::RightShoulder),
            (0x138, B::LeftTrigger),
            (0x139, B::RightTrigger),
            (0x13a, B::Select),
            (0x13b, B::Start),
            (0x13c, B::Guide),
            (0x13d, B::LeftStick),
            (0x13e, B::RightStick),
            (0x220, B::DPadUp),
            (0x221, B::DPadDown),
            (0x222, B::DPadLeft),
            (0x223, B::DPadRight),
        ];
        let hat = [
            (1, B::DPadUp),
            (2, B::DPadRight),
            (4, B::DPadDown),
            (8, B::DPadLeft),
        ];
        let axes = [
            (0x00, Axis::LeftX),
            (0x01, Axis::LeftY),
            (0x03, Axis::RightX),
            (0x04, Axis::RightY),
            (0x02, Axis::LeftTrigger),
            (0x05, Axis::RightTrigger),
            (0x15, Axis::LeftTrigger),
            (0x14, Axis::RightTrigger),
        ];
        let mut list: Vec<(Source, Target)> = keys
            .into_iter()
            .map(|(code, b)| (Source::Key(code), Target::Button(b)))
            .chain(
                hat.into_iter()
                    .map(|(mask, b)| (Source::Hat { hat: 0, mask }, Target::Button(b))),
            )
            .collect();
        for (code, axis) in axes {
            let (min, max) = range(code).unwrap_or(FULL);
            let source = Source::Axis {
                code,
                min,
                max,
                from: FULL.0,
                to: FULL.1,
            };
            push_axis(&mut list, source, axis);
        }
        Self::new(list)
    }

    /// The Xbox pads InputPlumber gives the apps: the kernel's layout, with X
    /// on `BTN_NORTH` as on a real one, and the Elite's paddles and Share
    /// button on codes of their own.
    pub(crate) fn inputplumber_xbox(range: impl Fn(u16) -> Option<(i32, i32)>) -> Self {
        let mut list = Self::kernel(range).list;
        for (source, target) in &mut list {
            match source {
                Source::Key(0x133) => *target = Target::Button(Button::West),
                Source::Key(0x134) => *target = Target::Button(Button::North),
                _ => {}
            }
        }
        // KEY_RECORD, and BTN_TRIGGER_HAPPY5 to 8.
        let more = [
            (0xa7, Button::Misc1),
            (0x2c4, Button::Paddle1),
            (0x2c5, Button::Paddle3),
            (0x2c6, Button::Paddle2),
            (0x2c7, Button::Paddle4),
        ];
        list.extend(more.map(|(code, b)| (Source::Key(code), Target::Button(b))));
        Self::new(list)
    }

    /// Whether a device with these keys is on the kernel's layout.
    pub(crate) fn on_kernel_layout(keys: &[u16]) -> bool {
        keys.contains(&BTN_SOUTH)
    }

    /// A key went down (`true`) or up.
    pub(crate) fn key(&mut self, code: u16, down: bool) -> Vec<Change> {
        self.update(|source, _| match source {
            Source::Key(c) if c == code => Some(Level::Active(down)),
            _ => None,
        })
    }

    /// An absolute axis moved.
    pub(crate) fn abs(&mut self, code: u16, value: i32) -> Vec<Change> {
        let hat = (ABS_HAT0X..=ABS_HAT3Y).contains(&code).then(|| {
            let i = usize::from(code - ABS_HAT0X);
            self.hats[i / 2][i % 2] = value;
            (i / 2) as u8
        });
        self.update(|source, hats| match source {
            Source::Hat { hat: h, mask } if Some(h) == hat => {
                Some(Level::Active(directions(hats[usize::from(h)]) & mask != 0))
            }
            Source::Axis {
                code: c, min, max, ..
            } if c == code => Some(Level::Value(over_full(value, min, max))),
            _ => None,
        })
    }

    /// Set each binding `level` has a say on; what changed: buttons in
    /// binding order, then axes.
    fn update(&mut self, level: impl Fn(Source, &[[i32; 2]; 4]) -> Option<Level>) -> Vec<Change> {
        let mut changes = Vec::new();
        let mut moved = [false; 6];
        for (i, (source, target)) in self.list.iter().enumerate() {
            let Some(level) = level(*source, &self.hats) else {
                continue;
            };
            let now = drive(*source, *target, level);
            if now == self.state[i] {
                continue;
            }
            self.state[i] = now;
            match *target {
                Target::Button(button) => changes.push(Change::Button(button, now != 0)),
                Target::Axis { axis, .. } => moved[axis_index(axis)] = true,
            }
        }
        for (i, axis) in AXES.iter().enumerate().filter(|(i, _)| moved[*i]) {
            let sum: i32 = self
                .list
                .iter()
                .zip(&self.state)
                .filter(|((_, t), _)| matches!(t, Target::Axis { axis: a, .. } if a == axis))
                .map(|(_, s)| *s)
                .sum();
            let value = sum.clamp(-32768, 32767);
            if value != self.axes[i] {
                self.axes[i] = value;
                changes.push(Change::Axis(*axis, value as i16));
            }
        }
        changes
    }
}

/// The whole of `axis`: a trigger is its button too.
pub(super) fn push_axis(list: &mut Vec<(Source, Target)>, source: Source, axis: Axis) {
    let button = axis.trigger_button();
    let (from, to) = if button.is_some() { (0, FULL.1) } else { FULL };
    list.push((source, Target::Axis { axis, from, to }));
    if let Some(button) = button {
        list.push((source, Target::Button(button)));
    }
}

/// What `source`, at `level`, drives `target` to.
fn drive(source: Source, target: Target, level: Level) -> i32 {
    match (target, level) {
        (Target::Button(_), Level::Active(on)) => i32::from(on),
        (Target::Button(_), Level::Value(v)) => {
            let Source::Axis { from, to, .. } = source else {
                return 0;
            };
            let middle = (from + to) / 2;
            i32::from(if from < to { v > middle } else { v < middle })
        }
        (Target::Axis { from, to, .. }, Level::Active(on)) => {
            if on {
                to
            } else {
                from
            }
        }
        (
            Target::Axis {
                from: out_from,
                to: out_to,
                ..
            },
            Level::Value(v),
        ) => {
            let Source::Axis { from, to, .. } = source else {
                return 0;
            };
            if v < from.min(to) || v > from.max(to) || from == to {
                return 0;
            }
            let scaled = i64::from(out_from)
                + (i64::from(v) - i64::from(from)) * (i64::from(out_to) - i64::from(out_from))
                    / (i64::from(to) - i64::from(from));
            scaled as i32
        }
    }
}

fn axis_index(axis: Axis) -> usize {
    AXES.iter()
        .position(|a| *a == axis)
        .expect("every axis is in AXES")
}

/// The direction bits for a hat's X and Y.
fn directions([x, y]: [i32; 2]) -> u8 {
    u8::from(y < 0) | u8::from(x > 0) << 1 | u8::from(y > 0) << 2 | u8::from(x < 0) << 3
}

/// An axis's value, its range over -32768 to 32767.
fn over_full(value: i32, min: i32, max: i32) -> i32 {
    if max <= min {
        return value.clamp(-32768, 32767);
    }
    let v = (i64::from(value) - i64::from(min)) * 65535 / (i64::from(max) - i64::from(min)) - 32768;
    v.clamp(-32768, 32767) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xpad_range(code: u16) -> Option<(i32, i32)> {
        // xpad: sticks -32768..32767, triggers (ABS_Z, ABS_RZ) 0..255.
        Some(if matches!(code, 2 | 5) {
            (0, 255)
        } else {
            (-32768, 32767)
        })
    }

    fn pressed(b: Button, on: bool) -> Change {
        Change::Button(b, on)
    }

    fn buttons(changes: &[Change]) -> Vec<Change> {
        changes
            .iter()
            .copied()
            .filter(|c| matches!(c, Change::Button(..)))
            .collect()
    }

    fn axis(changes: &[Change], which: Axis) -> Option<i16> {
        changes.iter().find_map(|c| match c {
            Change::Axis(a, v) if *a == which => Some(*v),
            _ => None,
        })
    }

    #[test]
    fn the_kernel_layout_maps_guide_and_the_hat() {
        let mut b = Bindings::kernel(xpad_range);
        assert_eq!(b.key(0x13c, true), [pressed(Button::Guide, true)]);
        assert_eq!(b.key(0x13c, false), [pressed(Button::Guide, false)]);
        // BTN_TRIGGER: a generic joystick's first button, unmapped.
        assert!(b.key(0x120, true).is_empty());
        assert_eq!(b.abs(0x10, -1), [pressed(Button::DPadLeft, true)]);
        assert_eq!(
            b.abs(0x10, 1),
            [
                pressed(Button::DPadRight, true),
                pressed(Button::DPadLeft, false)
            ]
        );
        assert_eq!(b.abs(0x11, 1), [pressed(Button::DPadDown, true)]);
        assert!(b.abs(0x11, 1).is_empty(), "no change, nothing");
    }

    #[test]
    fn the_kernel_layout_has_sticks_and_triggers() {
        let mut b = Bindings::kernel(xpad_range);
        assert_eq!(b.abs(0x00, 32767), [Change::Axis(Axis::LeftX, 32767)]);
        assert_eq!(b.abs(0x04, -32768), [Change::Axis(Axis::RightY, -32768)]);
        let full = b.abs(0x02, 255);
        assert_eq!(axis(&full, Axis::LeftTrigger), Some(32767));
        assert_eq!(buttons(&full), [pressed(Button::LeftTrigger, true)]);
        // The document's trigger axis, a hat code: an axis all the same.
        let mut doc = Bindings::kernel(|_| Some((0, 255)));
        assert_eq!(axis(&doc.abs(0x14, 255), Axis::RightTrigger), Some(32767));
    }

    #[test]
    fn an_analog_trigger_is_an_axis_and_a_button_past_halfway() {
        let mut b = Bindings::kernel(xpad_range);
        // ABS_Z, 0..255.
        let light = b.abs(2, 100);
        assert!(buttons(&light).is_empty());
        let v = axis(&light, Axis::LeftTrigger).unwrap();
        assert!((12000..13000).contains(&v), "{v}");
        assert_eq!(
            buttons(&b.abs(2, 200)),
            [pressed(Button::LeftTrigger, true)]
        );
        assert_eq!(b.abs(2, 255), [Change::Axis(Axis::LeftTrigger, 32767)]);
        let released = b.abs(2, 0);
        assert_eq!(buttons(&released), [pressed(Button::LeftTrigger, false)]);
        assert_eq!(axis(&released, Axis::LeftTrigger), Some(0));
    }

    #[test]
    fn a_stick_is_an_axis_and_no_button() {
        let mut b = Bindings::kernel(xpad_range);
        assert_eq!(b.abs(0, 32767), [Change::Axis(Axis::LeftX, 32767)]);
        assert_eq!(b.abs(1, -32768), [Change::Axis(Axis::LeftY, -32768)]);
        assert_eq!(b.abs(4, 100), [Change::Axis(Axis::RightY, 100)]);
        assert!(b.abs(4, 100).is_empty(), "no change, nothing");
    }

    #[test]
    fn only_a_pad_with_btn_south_is_on_the_kernel_layout() {
        assert!(Bindings::on_kernel_layout(&[0x130, 0x131]));
        assert!(!Bindings::on_kernel_layout(&[0x120, 0x121]));
    }

    #[test]
    fn values_span_the_axis() {
        assert_eq!(over_full(0, 0, 255), -32768);
        assert_eq!(over_full(255, 0, 255), 32767);
        assert_eq!(over_full(-32768, -32768, 32767), -32768);
        assert_eq!(over_full(7, 3, 3), 7);
    }

    #[test]
    fn inputplumbers_elite_has_paddles_and_x_on_the_left() {
        let mut b = Bindings::inputplumber_xbox(xpad_range);
        for (code, button) in [
            (0x130, Button::South),
            (0x133, Button::West),
            (0x134, Button::North),
            (0x2c4, Button::Paddle1),
            (0x2c6, Button::Paddle2),
        ] {
            assert_eq!(b.key(code, true), [pressed(button, true)]);
        }
    }
}
