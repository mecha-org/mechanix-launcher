//! One pad's bindings on its own codes: what each key, axis and hat
//! drives, and the buttons that come of its events.
//!
//! [`Bindings::sdl`] resolves an SDL [`Mapping`] through the device's
//! [`Layout`]; [`Bindings::kernel`] is the kernel's gamepad layout
//! (`Documentation/input/gamepad.rst`), which the in-kernel drivers follow,
//! for a pad no mapping names.
//!
//! An axis drives a button past the middle of its bound range, as SDL
//! reads one: SDL's -32768 to 32767 over the axis's own minimum and
//! maximum; a half (`+a2`) from its centre; inverted (`a2~`) the other way.

use super::layout::Layout;
use super::mapping::{Half, Input, Mapping, Output};
use crate::types::Button;

const ABS_HAT0X: u16 = 0x10;
const ABS_HAT3Y: u16 = 0x17;

/// What drives a button, on the device's codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Key(u16),
    /// Pressed once SDL's value for the axis is past the middle of
    /// `from`..`to`, towards `to`.
    Axis {
        code: u16,
        min: i32,
        max: i32,
        from: i32,
        to: i32,
    },
    /// Hat number (0 for `ABS_HAT0X`/`Y`), with SDL's direction bits.
    Hat {
        hat: u8,
        mask: u8,
    },
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Bindings {
    list: Vec<(Source, Button)>,
    /// Each binding's last state.
    pressed: Vec<bool>,
    /// Each hat's X and Y.
    hats: [[i32; 2]; 4],
}

impl Bindings {
    fn new(list: Vec<(Source, Button)>) -> Self {
        Bindings {
            pressed: vec![false; list.len()],
            list,
            hats: [[0; 2]; 4],
        }
    }

    /// The kernel's layout.
    pub(crate) fn kernel() -> Self {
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
        Self::new(
            keys.into_iter()
                .map(|(code, b)| (Source::Key(code), b))
                .chain(
                    hat.into_iter()
                        .map(|(mask, b)| (Source::Hat { hat: 0, mask }, b)),
                )
                .collect(),
        )
    }

    /// `mapping`, on a device of `layout` whose axes range as `range`
    /// says. Indices the device lacks are dropped.
    pub(crate) fn sdl(
        mapping: &Mapping,
        layout: &Layout,
        range: impl Fn(u16) -> Option<(i32, i32)>,
    ) -> Self {
        let list = mapping
            .bindings
            .iter()
            .filter_map(|b| {
                let button = match b.output {
                    Output::Button(button) | Output::Trigger(button) => button,
                    Output::Stick => return None,
                };
                let source = match b.input {
                    Input::Button(i) => Source::Key(*layout.buttons.get(i)?),
                    Input::Hat { index, mask } => Source::Hat {
                        hat: *layout.hats.get(index)?,
                        mask,
                    },
                    Input::Axis {
                        index,
                        half,
                        invert,
                    } => {
                        let code = *layout.axes.get(index)?;
                        let (min, max) = range(code).unwrap_or((-32768, 32767));
                        let (from, to) = match half {
                            Half::Full => (-32768, 32767),
                            Half::Positive => (0, 32767),
                            Half::Negative => (0, -32768),
                        };
                        let (from, to) = if invert { (to, from) } else { (from, to) };
                        Source::Axis {
                            code,
                            min,
                            max,
                            from,
                            to,
                        }
                    }
                };
                Some((source, button))
            })
            .collect();
        Self::new(list)
    }

    /// Whether the device has any of the codes bound.
    pub(crate) fn fits(&self, keys: &[u16], abs: &[u16]) -> bool {
        self.list.iter().any(|(source, _)| match *source {
            Source::Key(code) => keys.contains(&code),
            Source::Axis { code, .. } => abs.contains(&code),
            Source::Hat { hat, .. } => {
                let x = ABS_HAT0X + 2 * u16::from(hat);
                abs.contains(&x) || abs.contains(&(x + 1))
            }
        })
    }

    /// Let go of every button held, as they come.
    pub(crate) fn release(&mut self) -> Vec<(Button, bool)> {
        let held = self
            .list
            .iter()
            .zip(&mut self.pressed)
            .filter(|(_, p)| **p)
            .map(|((_, button), p)| {
                *p = false;
                (*button, false)
            })
            .collect();
        self.hats = [[0; 2]; 4];
        held
    }

    /// A key went down (`true`) or up.
    pub(crate) fn key(&mut self, code: u16, down: bool) -> Vec<(Button, bool)> {
        self.update(|source, _| match source {
            Source::Key(c) if c == code => Some(down),
            _ => None,
        })
    }

    /// An absolute axis moved.
    pub(crate) fn abs(&mut self, code: u16, value: i32) -> Vec<(Button, bool)> {
        if (ABS_HAT0X..=ABS_HAT3Y).contains(&code) {
            let i = usize::from(code - ABS_HAT0X);
            self.hats[i / 2][i % 2] = value;
            let hat = (i / 2) as u8;
            return self.update(|source, hats| match source {
                Source::Hat { hat: h, mask } if h == hat => {
                    Some(directions(hats[usize::from(h)]) & mask != 0)
                }
                _ => None,
            });
        }
        self.update(|source, _| match source {
            Source::Axis {
                code: c,
                min,
                max,
                from,
                to,
            } if c == code => {
                let v = sdl_value(value, min, max);
                let middle = (from + to) / 2;
                Some(if from < to { v > middle } else { v < middle })
            }
            _ => None,
        })
    }

    /// Set each binding `state` has a say on; the buttons that changed.
    fn update(
        &mut self,
        state: impl Fn(Source, &[[i32; 2]; 4]) -> Option<bool>,
    ) -> Vec<(Button, bool)> {
        let mut changed = Vec::new();
        for (i, (source, button)) in self.list.iter().enumerate() {
            if let Some(now) = state(*source, &self.hats)
                && now != self.pressed[i]
            {
                self.pressed[i] = now;
                changed.push((*button, now));
            }
        }
        changed
    }
}

/// SDL's direction bits for a hat's X and Y.
fn directions([x, y]: [i32; 2]) -> u8 {
    u8::from(y < 0) | u8::from(x > 0) << 1 | u8::from(y > 0) << 2 | u8::from(x < 0) << 3
}

/// An axis's value as SDL has it: its range over -32768 to 32767.
fn sdl_value(value: i32, min: i32, max: i32) -> i32 {
    if max <= min {
        return value.clamp(-32768, 32767);
    }
    let v = (i64::from(value) - i64::from(min)) * 65535 / (i64::from(max) - i64::from(min)) - 32768;
    v.clamp(-32768, 32767) as i32
}

#[cfg(test)]
mod tests {
    use super::super::layout::tests::xbox_360;
    use super::super::mapping::tests::XBOX_360;
    use super::*;

    fn xpad_range(code: u16) -> Option<(i32, i32)> {
        // xpad: sticks -32768..32767, triggers (ABS_Z, ABS_RZ) 0..255.
        Some(if matches!(code, 2 | 5) {
            (0, 255)
        } else {
            (-32768, 32767)
        })
    }

    fn xbox() -> Bindings {
        let mapping = Mapping::parse(XBOX_360).unwrap().unwrap();
        Bindings::sdl(&mapping, &xbox_360(), xpad_range)
    }

    #[test]
    fn the_kernel_layout_maps_guide_and_the_hat() {
        let mut b = Bindings::kernel();
        assert_eq!(b.key(0x13c, true), [(Button::Guide, true)]);
        assert_eq!(b.key(0x13c, false), [(Button::Guide, false)]);
        // BTN_TRIGGER: a generic joystick's first button, unmapped.
        assert!(b.key(0x120, true).is_empty());
        assert_eq!(b.abs(0x10, -1), [(Button::DPadLeft, true)]);
        assert_eq!(
            b.abs(0x10, 1),
            [(Button::DPadRight, true), (Button::DPadLeft, false)]
        );
        assert_eq!(b.abs(0x11, 1), [(Button::DPadDown, true)]);
        assert!(b.abs(0x11, 1).is_empty(), "no change, nothing");
    }

    #[test]
    fn an_sdl_mapping_goes_through_the_devices_indices() {
        let mut b = xbox();
        // guide:b8, which is BTN_MODE on this pad.
        assert_eq!(b.key(0x13c, true), [(Button::Guide, true)]);
        // x:b2 is BTN_X (0x133), the west button.
        assert_eq!(b.key(0x133, true), [(Button::West, true)]);
        assert_eq!(b.abs(0x11, -1), [(Button::DPadUp, true)]);
    }

    #[test]
    fn an_analog_trigger_presses_past_halfway() {
        let mut b = xbox();
        // lefttrigger:a2, ABS_Z, 0..255.
        assert!(b.abs(2, 100).is_empty());
        assert_eq!(b.abs(2, 200), [(Button::LeftTrigger, true)]);
        assert!(b.abs(2, 255).is_empty());
        assert_eq!(b.abs(2, 0), [(Button::LeftTrigger, false)]);
        // A stick drives no button.
        assert!(b.abs(0, 32767).is_empty());
    }

    /// A generic pad off the kernel's layout, its buttons from
    /// `BTN_TRIGGER` and its D-pad on half axes, mapped in the
    /// database's style.
    #[test]
    fn a_generic_pad_maps_through_its_mapping() {
        let layout = Layout::new(0x120..0x12c, [0, 1, 6]);
        let mapping = Mapping::parse(
            "03000000790000000600000010010000,Generic USB Joystick,a:b2,b:b1,y:b0,x:b3,guide:b12,dpleft:-a2,dpright:+a2,platform:Linux,",
        )
        .unwrap()
        .unwrap();
        let mut b = Bindings::sdl(&mapping, &layout, |_| Some((0, 255)));
        assert_eq!(b.key(0x120, true), [(Button::North, true)]);
        assert_eq!(b.key(0x122, true), [(Button::South, true)]);
        // b12 is past its buttons: dropped.
        assert_eq!(b.list.len(), 6);
        assert!(b.fits(&[0x120], &[]));
        // a2 is code 6 here (ABS_THROTTLE), 0..255, centred at 127.
        assert!(b.abs(6, 128).is_empty());
        assert_eq!(b.abs(6, 0), [(Button::DPadLeft, true)]);
        assert_eq!(
            b.abs(6, 255),
            [(Button::DPadLeft, false), (Button::DPadRight, true)]
        );
    }

    #[test]
    fn an_inverted_axis_presses_the_other_way() {
        let layout = Layout::new([], [5]);
        let mapping = Mapping::parse("03000000000000000000000000000000,Pad,righttrigger:a0~")
            .unwrap()
            .unwrap();
        let mut b = Bindings::sdl(&mapping, &layout, |_| Some((0, 255)));
        assert!(b.abs(5, 255).is_empty());
        assert_eq!(b.abs(5, 0), [(Button::RightTrigger, true)]);
    }

    #[test]
    fn released_lets_go_of_what_is_held() {
        let mut b = Bindings::kernel();
        b.key(0x130, true);
        b.abs(0x11, -1);
        assert_eq!(
            b.release(),
            [(Button::South, false), (Button::DPadUp, false)]
        );
        assert!(b.release().is_empty());
        assert_eq!(b.abs(0x11, -1), [(Button::DPadUp, true)]);
    }

    #[test]
    fn the_kernel_layout_fits_only_a_pad_on_it() {
        let kernel = Bindings::kernel();
        assert!(kernel.fits(&[0x130], &[]));
        assert!(kernel.fits(&[], &[0x10]));
        assert!(!kernel.fits(&[0x120, 0x121], &[0, 1]));
    }

    #[test]
    fn sdl_values_span_the_axis() {
        assert_eq!(sdl_value(0, 0, 255), -32768);
        assert_eq!(sdl_value(255, 0, 255), 32767);
        assert_eq!(sdl_value(-32768, -32768, 32767), -32768);
        assert_eq!(sdl_value(7, 3, 3), 7);
    }
}
