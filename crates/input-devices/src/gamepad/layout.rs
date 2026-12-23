//! SDL's indices on an evdev device, which a mapping's `bN`, `aN` and
//! `hN` count in (SDL's Linux joystick driver, `ConfigJoystick`):
//!
//! - buttons: every key code from `BTN_JOYSTICK` up, then those below it,
//!   each in code order;
//! - axes: every absolute axis in code order, but the hats';
//! - hats: every `ABS_HAT0X`/`Y` to `ABS_HAT3X`/`Y` pair with either axis.

const BTN_JOYSTICK: u16 = 0x120;
const KEY_MAX: u16 = 0x2ff;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT3Y: u16 = 0x17;
const ABS_MAX: u16 = 0x3f;

/// What SDL's indices are on one device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Layout {
    /// Key codes, by button index.
    pub buttons: Vec<u16>,
    /// Axis codes, by axis index.
    pub axes: Vec<u16>,
    /// Hat numbers (0 for `ABS_HAT0X`/`Y`), by hat index.
    pub hats: Vec<u8>,
}

impl Layout {
    /// From the key and absolute axis codes the device has.
    pub(crate) fn new(
        keys: impl IntoIterator<Item = u16>,
        abs: impl IntoIterator<Item = u16>,
    ) -> Self {
        let mut keys: Vec<u16> = keys.into_iter().filter(|&k| k < KEY_MAX).collect();
        keys.sort_unstable();
        keys.dedup();
        let (low, high): (Vec<u16>, Vec<u16>) = keys.into_iter().partition(|&k| k < BTN_JOYSTICK);
        let mut abs: Vec<u16> = abs.into_iter().filter(|&a| a < ABS_MAX).collect();
        abs.sort_unstable();
        abs.dedup();
        let hats = (0..4u8)
            .filter(|&n| {
                let x = ABS_HAT0X + 2 * u16::from(n);
                abs.contains(&x) || abs.contains(&(x + 1))
            })
            .collect();
        Layout {
            buttons: high.into_iter().chain(low).collect(),
            axes: abs
                .into_iter()
                .filter(|a| !(ABS_HAT0X..=ABS_HAT3Y).contains(a))
                .collect(),
            hats,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// This host's Xbox 360 pad, from sysfs: `capabilities/key`
    /// `7cdb000000000000 0 0 0 0`, `capabilities/abs` `3003f`.
    pub(crate) fn xbox_360() -> Layout {
        let keys = (0..16u16)
            .filter(|bit| 0x7cdb & (1 << bit) != 0)
            .map(|bit| 0x130 + bit);
        let abs = (0..18u16).filter(|bit| 0x3003f & (1 << bit) != 0);
        Layout::new(keys, abs)
    }

    #[test]
    fn an_xbox_360_pads_indices_are_the_databases() {
        let layout = xbox_360();
        // a b x y lb rb back start guide ls rs: b0 to b10.
        assert_eq!(
            layout.buttons,
            [
                0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e
            ]
        );
        // X Y Z RX RY RZ: a0 to a5, the hat's axes not among them.
        assert_eq!(layout.axes, [0, 1, 2, 3, 4, 5]);
        assert_eq!(layout.hats, [0]);
    }

    #[test]
    fn keys_below_btn_joystick_come_last() {
        // KEY_BACK (0x9e) and BTN_TRIGGER (0x120), BTN_THUMB (0x121).
        let layout = Layout::new([0x121, 0x9e, 0x120], []);
        assert_eq!(layout.buttons, [0x120, 0x121, 0x9e]);
    }

    #[test]
    fn a_hat_counts_by_either_axis_in_order() {
        // ABS_HAT1Y alone, then ABS_HAT3X: h0 is hat 1, h1 hat 3.
        let layout = Layout::new([], [0x13, 0x16, 0x00]);
        assert_eq!(layout.hats, [1, 3]);
        assert_eq!(layout.axes, [0]);
    }
}
