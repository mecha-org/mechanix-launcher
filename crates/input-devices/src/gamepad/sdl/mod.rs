//! SDL's mappings, for pads read directly: which index on a pad is which
//! button.
//!
//! [`bindings`] is all the rest of the crate uses. To go without them, delete
//! this directory, that call, the ids in [`Hardware`] that only it reads, and
//! `resources/gamecontrollerdb/` with its entries in `nfpm.yaml`.
//!
//! - A pad is found by its [`Guid`] in the environment's mappings, else in
//!   the database's ([`mappings`]), read when the first pad is opened.
//! - A mapping's indices are resolved to the pad's codes by its [`Layout`].
//!   A half of an axis (`+a2`) is from its centre, inverted (`a2~`) the other
//!   way.

mod guid;
mod layout;
mod mapping;
mod mappings;

use std::sync::LazyLock;

use super::Hardware;
use super::bindings::{Bindings, FULL, Source, Target, push_axis};
use guid::Guid;
use layout::Layout;
use mapping::{Half, Input, Mapping, Output};
use mappings::Mappings;

/// The bindings SDL's mapping for `pad` gives, if there is one.
pub(super) fn bindings(pad: &Hardware) -> Option<Bindings> {
    static MAPPINGS: LazyLock<Mappings> = LazyLock::new(Mappings::load);
    let guid = Guid::evdev(pad.bus, pad.vendor, pad.product, pad.version, &pad.name);
    let Some((mapping, layer)) = MAPPINGS.find(guid) else {
        // What a mapping for it would be written with.
        tracing::info!(name = pad.name, %guid, "input-devices: no SDL mapping for this gamepad");
        return None;
    };
    tracing::info!(%guid, ?layer, name = mapping.name, "input-devices: gamepad mapped by SDL's");
    let abs = pad.abs.iter().map(|a| a.0);
    let layout = Layout::new(pad.keys.iter().copied(), abs);
    let list = resolve(mapping, &layout, |code| pad.range(code));
    Some(Bindings::new(list))
}

/// `mapping`, on a device of `layout` whose axes range as `range` says.
/// Indices the device lacks are dropped.
fn resolve(
    mapping: &Mapping,
    layout: &Layout,
    range: impl Fn(u16) -> Option<(i32, i32)>,
) -> Vec<(Source, Target)> {
    let mut list = Vec::new();
    for b in &mapping.bindings {
        let source = match b.input {
            Input::Button(i) => layout.buttons.get(i).map(|&code| Source::Key(code)),
            Input::Hat { index, mask } => {
                layout.hats.get(index).map(|&hat| Source::Hat { hat, mask })
            }
            Input::Axis {
                index,
                half,
                invert,
            } => layout
                .axes
                .get(index)
                .map(|&code| axis_source(code, half, invert, &range)),
        };
        let Some(source) = source else { continue };
        match b.output {
            Output::Button(button) => list.push((source, Target::Button(button))),
            Output::Axis(axis, Half::Full) => push_axis(&mut list, source, axis),
            Output::Axis(axis, half) => {
                let (from, to) = span(half);
                list.push((source, Target::Axis { axis, from, to }));
            }
        }
    }
    list
}

/// An axis's source bound to `half` of it, `invert`ed or not.
fn axis_source(
    code: u16,
    half: Half,
    invert: bool,
    range: &impl Fn(u16) -> Option<(i32, i32)>,
) -> Source {
    let (min, max) = range(code).unwrap_or(FULL);
    let (from, to) = span(half);
    let (from, to) = if invert { (to, from) } else { (from, to) };
    Source::Axis {
        code,
        min,
        max,
        from,
        to,
    }
}

/// The range of a whole axis or a half.
fn span(half: Half) -> (i32, i32) {
    match half {
        Half::Full => FULL,
        Half::Positive => (0, FULL.1),
        Half::Negative => (0, FULL.0),
    }
}

#[cfg(test)]
mod tests {
    use super::super::bindings::Change;
    use super::layout::tests::xbox_360;
    use super::mapping::tests::XBOX_360;
    use super::*;
    use crate::types::{Axis, Button};

    fn bound(
        mapping: &Mapping,
        layout: &Layout,
        range: impl Fn(u16) -> Option<(i32, i32)>,
    ) -> Bindings {
        Bindings::new(resolve(mapping, layout, range))
    }

    fn xbox() -> Bindings {
        let mapping = Mapping::parse(XBOX_360).unwrap().unwrap();
        bound(&mapping, &xbox_360(), |code| {
            Some(if matches!(code, 2 | 5) {
                (0, 255)
            } else {
                FULL
            })
        })
    }

    fn pressed(b: Button, on: bool) -> Change {
        Change::Button(b, on)
    }

    #[test]
    fn a_whole_trigger_is_its_button_too() {
        // lefttrigger:a2.
        assert_eq!(
            xbox().abs(2, 255),
            [
                pressed(Button::LeftTrigger, true),
                Change::Axis(Axis::LeftTrigger, 32767)
            ]
        );
    }

    #[test]
    fn an_sdl_mapping_goes_through_the_devices_indices() {
        let mut b = xbox();
        // guide:b8, which is BTN_MODE on this pad.
        assert_eq!(b.key(0x13c, true), [pressed(Button::Guide, true)]);
        // x:b2 is BTN_X (0x133), the west button (xpad's is on BTN_X,
        // which the kernel's layout has as north).
        assert_eq!(b.key(0x133, true), [pressed(Button::West, true)]);
        assert_eq!(b.abs(0x11, -1), [pressed(Button::DPadUp, true)]);
    }

    #[test]
    fn halves_of_a_stick_sum_into_it() {
        // A D-pad style stick on two buttons, and a half axis.
        let layout = Layout::new([0x120, 0x121], [0]);
        let mapping =
            Mapping::parse("03000000000000000000000000000000,Pad,-leftx:b0,+leftx:b1,+lefty:a0")
                .unwrap()
                .unwrap();
        let mut b = bound(&mapping, &layout, |_| Some((-100, 100)));
        assert_eq!(b.key(0x120, true), [Change::Axis(Axis::LeftX, -32768)]);
        assert_eq!(b.key(0x121, true), [Change::Axis(Axis::LeftX, -1)]);
        assert_eq!(b.key(0x120, false), [Change::Axis(Axis::LeftX, 32767)]);
        // +lefty from the whole of a0: its bottom half is lefty's 0.
        assert!(b.abs(0, -100).is_empty());
        assert_eq!(b.abs(0, 100), [Change::Axis(Axis::LeftY, 32767)]);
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
        let mut b = bound(&mapping, &layout, |_| Some((0, 255)));
        assert_eq!(b.key(0x120, true), [pressed(Button::North, true)]);
        assert_eq!(b.key(0x122, true), [pressed(Button::South, true)]);
        // b12 is past its buttons: dropped.
        assert_eq!(resolve(&mapping, &layout, |_| Some((0, 255))).len(), 6);
        assert!(!Bindings::on_kernel_layout(
            &(0x120..0x12c).collect::<Vec<_>>()
        ));
        // a2 is code 6 here (ABS_THROTTLE), 0..255, centred at 127.
        assert!(b.abs(6, 128).is_empty());
        assert_eq!(b.abs(6, 0), [pressed(Button::DPadLeft, true)]);
        assert_eq!(
            b.abs(6, 255),
            [
                pressed(Button::DPadLeft, false),
                pressed(Button::DPadRight, true)
            ]
        );
    }

    #[test]
    fn an_inverted_axis_goes_the_other_way() {
        let layout = Layout::new([], [5]);
        let mapping = Mapping::parse("03000000000000000000000000000000,Pad,righttrigger:a0~")
            .unwrap()
            .unwrap();
        let mut b = bound(&mapping, &layout, |_| Some((0, 255)));
        assert!(b.abs(5, 255).is_empty());
        let pulled = b.abs(5, 0);
        assert_eq!(
            pulled,
            [
                pressed(Button::RightTrigger, true),
                Change::Axis(Axis::RightTrigger, 32767)
            ]
        );
    }
}
