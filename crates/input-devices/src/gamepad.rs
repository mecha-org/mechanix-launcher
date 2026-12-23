//! Gamepad buttons, read from each pad's evdev node beside whoever else
//! reads it (a game): never grabbed, so the pad works in the game as ever,
//! and the shell hears Guide even over a fullscreen one.
//!
//! - A pad's node is opened read-only once it is attached; the session's
//!   user may, by udev's `uaccess`. One that won't open is logged, and stays
//!   attached without buttons.
//! - A poll is kept armed on the ring; each readiness drains the node with
//!   `evdev`, which resyncs after the kernel drops events.
//! - Buttons map by the kernel's gamepad layout
//!   (`Documentation/input/gamepad.rst`), which the in-kernel drivers
//!   (xpad, hid-playstation, hid-nintendo, hid-microsoft) follow; a D-pad
//!   on a hat axis comes as the D-pad buttons. A pad off that layout
//!   (`BTN_TRIGGER` and on) maps nothing yet: SDL's controller database
//!   is the place to map it.

use std::io;
use std::os::fd::AsFd;

use app::prelude::*;
use evdev::EventSummary;
use ring::prelude::*;
use rustix::event::PollFlags;
use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;

use crate::types::{Button, DeviceId, GamepadButton, InputDevices, Kind};

const BTN_SOUTH: u16 = 0x130;
const BTN_EAST: u16 = 0x131;
const BTN_NORTH: u16 = 0x133;
const BTN_WEST: u16 = 0x134;
const BTN_TL: u16 = 0x136;
const BTN_TR: u16 = 0x137;
const BTN_TL2: u16 = 0x138;
const BTN_TR2: u16 = 0x139;
const BTN_SELECT: u16 = 0x13a;
const BTN_START: u16 = 0x13b;
const BTN_MODE: u16 = 0x13c;
const BTN_THUMBL: u16 = 0x13d;
const BTN_THUMBR: u16 = 0x13e;
const BTN_DPAD_UP: u16 = 0x220;
const BTN_DPAD_DOWN: u16 = 0x221;
const BTN_DPAD_LEFT: u16 = 0x222;
const BTN_DPAD_RIGHT: u16 = 0x223;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;

/// The button a key code is, on the kernel's layout.
pub(crate) fn button(code: u16) -> Option<Button> {
    Some(match code {
        BTN_SOUTH => Button::South,
        BTN_EAST => Button::East,
        BTN_NORTH => Button::North,
        BTN_WEST => Button::West,
        BTN_TL => Button::LeftShoulder,
        BTN_TR => Button::RightShoulder,
        BTN_TL2 => Button::LeftTrigger,
        BTN_TR2 => Button::RightTrigger,
        BTN_SELECT => Button::Select,
        BTN_START => Button::Start,
        BTN_MODE => Button::Guide,
        BTN_THUMBL => Button::LeftStick,
        BTN_THUMBR => Button::RightStick,
        BTN_DPAD_UP => Button::DPadUp,
        BTN_DPAD_DOWN => Button::DPadDown,
        BTN_DPAD_LEFT => Button::DPadLeft,
        BTN_DPAD_RIGHT => Button::DPadRight,
        _ => return None,
    })
}

/// The D-pad buttons a hat axis moving from `old` to `new` lets go of and
/// presses, in that order.
pub(crate) fn hat(axis: u16, old: i32, new: i32) -> Vec<(Button, bool)> {
    let (neg, pos) = match axis {
        ABS_HAT0X => (Button::DPadLeft, Button::DPadRight),
        ABS_HAT0Y => (Button::DPadUp, Button::DPadDown),
        _ => return Vec::new(),
    };
    let side = |v: i32| match v.signum() {
        -1 => Some(neg),
        1 => Some(pos),
        _ => None,
    };
    let (was, is) = (side(old), side(new));
    if was == is {
        return Vec::new();
    }
    was.map(|b| (b, false))
        .into_iter()
        .chain(is.map(|b| (b, true)))
        .collect()
}

/// One pad node being read.
struct Pad {
    pad: DeviceId,
    syspath: String,
    device: evdev::Device,
    poll: Option<Token>,
    hat: [i32; 2],
}

#[derive(Default)]
pub(crate) struct Pads(Vec<Pad>);
impl Resource for Pads {}

fn open(devnode: &str) -> io::Result<evdev::Device> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let fd = rustix::fs::open(devnode, flags, Mode::empty())?;
    evdev::Device::from_fd(fd)
}

/// Read every gamepad node attached, and stop reading the ones that went.
pub(crate) fn sync(app: &mut App) {
    let wanted: Vec<(DeviceId, String, Option<String>)> = app
        .resource::<InputDevices>()
        .iter()
        .flat_map(|e| {
            e.nodes
                .iter()
                .filter(|n| n.kind == Kind::Gamepad)
                .map(move |n| (e.id, n.syspath.clone(), n.devnode.clone()))
        })
        .collect();
    let (mut pads, mut ring) = app.query::<(ResMut<Pads>, ResMut<Ring>)>();
    pads.0.retain_mut(|p| {
        let keep = wanted.iter().any(|w| w.0 == p.pad && w.1 == p.syspath);
        if !keep && let Some(token) = p.poll.take() {
            ring.abandon(token);
        }
        keep
    });
    for (pad, syspath, devnode) in wanted {
        if pads.0.iter().any(|p| p.syspath == syspath) {
            continue;
        }
        let Some(devnode) = devnode else { continue };
        match open(&devnode) {
            Ok(device) => {
                let poll = Some(ring.poll(device.as_fd(), PollFlags::IN.bits().into()));
                tracing::debug!(%pad, devnode, "input-devices: reading gamepad");
                pads.0.push(Pad {
                    pad,
                    syspath,
                    device,
                    poll,
                    hat: [0, 0],
                });
            }
            Err(error) => {
                tracing::warn!(%pad, devnode, %error, "input-devices: gamepad won't open, no buttons from it");
            }
        }
    }
}

/// A pad's node is readable: drain it, raise its buttons, poll again. One
/// that fails or hangs up stops being read; udev's remove follows.
pub(crate) fn on_io(app: &mut App, e: &IoEvent) {
    let mut heard = Vec::new();
    {
        let (mut pads, mut ring) = app.query::<(ResMut<Pads>, ResMut<Ring>)>();
        let Some(at) = pads.0.iter().position(|p| p.poll == Some(e.token)) else {
            return;
        };
        ring.finish(e.token);
        let pad = &mut pads.0[at];
        pad.poll = None;
        let hung_up = e.result < 0
            || e.result & i32::from((PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL).bits())
                != 0;
        let ok = !hung_up && drain(pad, &mut heard);
        if ok {
            pad.poll = Some(ring.poll(pad.device.as_fd(), PollFlags::IN.bits().into()));
        } else {
            tracing::debug!(pad = %pad.pad, "input-devices: gamepad gone");
            pads.0.remove(at);
        }
    }
    for button in heard {
        app.signal(button);
    }
}

/// Read until the node is empty. False once it fails.
fn drain(pad: &mut Pad, heard: &mut Vec<GamepadButton>) -> bool {
    loop {
        let events = match pad.device.fetch_events() {
            Ok(events) => events.collect::<Vec<_>>(),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return true,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                if error.raw_os_error() != Some(Errno::NODEV.raw_os_error()) {
                    tracing::warn!(pad = %pad.pad, %error, "input-devices: gamepad read failed");
                }
                return false;
            }
        };
        for event in events {
            match event.destructure() {
                // 2 is the kernel's autorepeat.
                EventSummary::Key(_, code, value @ (0 | 1)) => {
                    if let Some(button) = button(code.code()) {
                        heard.push(GamepadButton {
                            pad: pad.pad,
                            button,
                            pressed: value == 1,
                        });
                    }
                }
                EventSummary::AbsoluteAxis(_, axis, value)
                    if matches!(axis.0, ABS_HAT0X | ABS_HAT0Y) =>
                {
                    let i = usize::from(axis.0 - ABS_HAT0X);
                    let old = std::mem::replace(&mut pad.hat[i], value);
                    heard.extend(
                        hat(axis.0, old, value)
                            .into_iter()
                            .map(|(button, pressed)| GamepadButton {
                                pad: pad.pad,
                                button,
                                pressed,
                            }),
                    );
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_layout_maps() {
        assert_eq!(button(BTN_MODE), Some(Button::Guide));
        assert_eq!(button(BTN_SOUTH), Some(Button::South));
        assert_eq!(button(BTN_DPAD_LEFT), Some(Button::DPadLeft));
        // BTN_TRIGGER: a generic joystick's first button, unmapped.
        assert_eq!(button(0x120), None);
    }

    #[test]
    fn a_hat_presses_and_lets_go_of_the_dpad() {
        assert_eq!(hat(ABS_HAT0X, 0, -1), [(Button::DPadLeft, true)]);
        assert_eq!(hat(ABS_HAT0X, -1, 0), [(Button::DPadLeft, false)]);
        assert_eq!(
            hat(ABS_HAT0Y, -1, 1),
            [(Button::DPadUp, false), (Button::DPadDown, true)]
        );
        assert!(hat(ABS_HAT0Y, 1, 1).is_empty());
        assert!(hat(0x00, 0, 1).is_empty());
    }
}
