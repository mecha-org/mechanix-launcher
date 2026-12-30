//! Gamepad buttons, read from each pad's evdev node beside whoever else
//! reads it (a game): never grabbed, so the pad works in the game as ever,
//! and the shell hears Guide even over a fullscreen one. Not the pads that
//! InputPlumber reads: they are [`crate::inputplumber`]'s.
//!
//! The pads that InputPlumber gives the apps instead are read here too, though
//! they are no devices attached. They say what an app's pad does, for the
//! screen to stay on and for buttons bound without Guide, such as a paddle.
//! Their Guide is not heard: the user's comes to us alone, and one that
//! arrives there is InputPlumber's own, meant for the app.
//!
//! - A pad's node is opened read-only once it is attached; the session's
//!   user may, by udev's `uaccess`. One that won't open is logged, and stays
//!   attached without buttons.
//! - A poll is kept armed on the ring; each readiness drains the node with
//!   `evdev`, which resyncs after the kernel drops events.
//! - Its buttons map by SDL's mapping for it ([`sdl`]); with none, by the
//!   kernel's gamepad layout, which the in-kernel drivers (xpad,
//!   hid-playstation, hid-nintendo, hid-microsoft) follow. A pad off that
//!   layout with no mapping is logged, and gives nothing.
//! - Its axes come as [`GamepadAxis`]: sticks and analog triggers, which
//!   are buttons too, pressed past halfway.

mod bindings;
mod sdl;

use std::io;
use std::os::fd::AsFd;

use app::prelude::*;
use evdev::EventSummary;
use ring::prelude::*;
use rustix::event::PollFlags;
use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;

use crate::classify::{Emulated, NodeInfo, emulated_pad};
use crate::types::{Button, DeviceId, GamepadAxis, GamepadButton, GamepadLost, InputDevices, Kind};
use bindings::{Bindings, Change};

/// What a pad's node says it is.
struct Hardware {
    name: String,
    bus: u16,
    vendor: u16,
    product: u16,
    version: u16,
    /// Its key codes, and its absolute axes' with their ranges.
    keys: Vec<u16>,
    abs: Vec<(u16, (i32, i32))>,
}

impl Hardware {
    fn of(device: &evdev::Device) -> Self {
        let id = device.input_id();
        Hardware {
            name: device.name().unwrap_or_default().to_owned(),
            bus: id.bus_type().0,
            vendor: id.vendor(),
            product: id.product(),
            version: id.version(),
            keys: device
                .supported_keys()
                .map(|k| k.iter().map(|k| k.code()).collect())
                .unwrap_or_default(),
            abs: device
                .get_absinfo()
                .map(|a| {
                    a.map(|(code, info)| (code.0, (info.minimum(), info.maximum())))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn range(&self, code: u16) -> Option<(i32, i32)> {
        self.abs.iter().find(|a| a.0 == code).map(|a| a.1)
    }
}

/// How `pad`'s codes map.
fn bind(pad: &Hardware, emulated: Option<Emulated>) -> Bindings {
    if emulated == Some(Emulated::Xbox) {
        return Bindings::inputplumber_xbox(|code| pad.range(code));
    }
    if let Some(bindings) = sdl::bindings(pad) {
        return bindings;
    }
    if Bindings::on_kernel_layout(&pad.keys) {
        tracing::info!(
            name = pad.name,
            "input-devices: gamepad on the kernel's layout"
        );
        return Bindings::kernel(|code| pad.range(code));
    }
    // Its codes mean what its driver says: guessed, a right stick on ABS_Z
    // would come as a trigger.
    tracing::warn!(
        name = pad.name,
        "input-devices: gamepad off the kernel's layout and not mapped: nothing from it"
    );
    Bindings::default()
}

/// One pad node being read.
struct Pad {
    pad: DeviceId,
    syspath: String,
    device: evdev::Device,
    poll: Option<Token>,
    bindings: Bindings,
    emulated: Option<Emulated>,
}

/// A node to read.
#[derive(Debug, Clone)]
struct Wanted {
    pad: DeviceId,
    syspath: String,
    devnode: Option<String>,
    emulated: Option<Emulated>,
}

#[derive(Default)]
pub(crate) struct Pads {
    open: Vec<Pad>,
    /// The nodes InputPlumber reads, by kernel name (`event5`): it may have
    /// moved them out of `/dev/input`.
    inputplumbers: Vec<String>,
    /// The pads it gives the apps.
    emulated: Vec<Wanted>,
}
impl Resource for Pads {}

fn open(devnode: &str) -> io::Result<evdev::Device> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let fd = rustix::fs::open(devnode, flags, Mode::empty())?;
    evdev::Device::from_fd(fd)
}

/// The last part of a path: a node's kernel name.
fn kernel_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// InputPlumber reads `nodes`, and no others: leave them alone.
pub(crate) fn leave_to_inputplumber(app: &mut App, nodes: Vec<String>) {
    let names: Vec<String> = nodes.iter().map(|n| kernel_name(n).to_owned()).collect();
    if app.resource::<Pads>().inputplumbers != names {
        app.resource_mut::<Pads>().inputplumbers = names;
        sync(app);
    }
}

/// Take in `node` if it is a pad that InputPlumber gives the apps. Whether it
/// is.
pub(crate) fn take_emulated(app: &mut App, node: &NodeInfo) -> bool {
    let emulated = emulated_pad(node);
    if emulated.is_none() {
        return false;
    }
    let known = &app.resource::<Pads>().emulated;
    if !known.iter().any(|k| k.syspath == node.syspath) {
        let pad = app.resource_mut::<InputDevices>().new_id();
        tracing::info!(%pad, name = node.name, "input-devices: a gamepad InputPlumber gives the apps");
        app.resource_mut::<Pads>().emulated.push(Wanted {
            pad,
            syspath: node.syspath.clone(),
            devnode: node.devnode.clone(),
            emulated,
        });
    }
    // Known, it may open now.
    sync(app);
    true
}

/// `syspath` is gone. Whether it was a pad InputPlumber gave the apps.
pub(crate) fn forget_emulated(app: &mut App, syspath: &str) -> bool {
    let known = &app.resource::<Pads>().emulated;
    let Some(at) = known.iter().position(|k| k.syspath == syspath) else {
        return false;
    };
    app.resource_mut::<Pads>().emulated.remove(at);
    sync(app);
    true
}

pub(crate) fn emulated_syspaths(app: &App) -> Vec<String> {
    let known = app.resource::<Pads>().emulated.iter();
    known.map(|k| k.syspath.clone()).collect()
}

/// Read every gamepad node attached that is ours to read, and stop reading
/// the others.
pub(crate) fn sync(app: &mut App) {
    let Pads {
        inputplumbers,
        emulated,
        ..
    } = app.resource::<Pads>();
    let wanted: Vec<Wanted> = app
        .resource::<InputDevices>()
        .iter()
        .flat_map(|e| {
            e.nodes
                .iter()
                .filter(|n| n.kind == Kind::Gamepad)
                .filter(|n| !inputplumbers.iter().any(|i| i == kernel_name(&n.syspath)))
                .map(move |n| Wanted {
                    pad: e.id,
                    syspath: n.syspath.clone(),
                    devnode: n.devnode.clone(),
                    emulated: None,
                })
        })
        .chain(emulated.iter().cloned())
        .collect();
    let (mut pads, mut ring) = app.query::<(ResMut<Pads>, ResMut<Ring>)>();
    let mut lost = Vec::new();
    pads.open.retain_mut(|p| {
        let keep = wanted
            .iter()
            .any(|w| w.pad == p.pad && w.syspath == p.syspath);
        if !keep {
            lost.push(p.pad);
            if let Some(token) = p.poll.take() {
                ring.abandon(token);
            }
        }
        keep
    });
    for w in wanted {
        let Wanted {
            pad,
            syspath,
            devnode,
            emulated,
        } = w;
        if pads.open.iter().any(|p| p.syspath == syspath) {
            continue;
        }
        let Some(devnode) = devnode else { continue };
        match open(&devnode) {
            Ok(device) => {
                tracing::debug!(%pad, devnode, "input-devices: reading gamepad");
                let poll = Some(ring.poll(device.as_fd(), PollFlags::IN.bits().into()));
                pads.open.push(Pad {
                    pad,
                    syspath,
                    poll,
                    bindings: bind(&Hardware::of(&device), emulated),
                    device,
                    emulated,
                });
            }
            Err(error) => {
                tracing::warn!(%pad, devnode, %error, "input-devices: gamepad won't open, no buttons from it");
            }
        }
    }
    for pad in lost {
        app.signal(GamepadLost { pad });
    }
}

/// Raise what came of pads' events, each as its signal.
fn raise(app: &mut App, heard: Vec<(DeviceId, Change)>) {
    for (pad, change) in heard {
        match change {
            Change::Button(button, pressed) => app.signal(GamepadButton {
                pad,
                button,
                pressed,
            }),
            Change::Axis(axis, value) => app.signal(GamepadAxis { pad, axis, value }),
        };
    }
}

/// A pad's node is readable: drain it, raise what came of it, poll again. One
/// that fails or hangs up stops being read; udev's remove follows.
pub(crate) fn on_io(app: &mut App, e: &IoEvent) {
    let mut heard = Vec::new();
    let mut lost = None;
    {
        let (mut pads, mut ring) = app.query::<(ResMut<Pads>, ResMut<Ring>)>();
        let Some(at) = pads.open.iter().position(|p| p.poll == Some(e.token)) else {
            return;
        };
        ring.finish(e.token);
        let pad = &mut pads.open[at];
        pad.poll = None;
        let hung_up = e.result < 0
            || e.result & i32::from((PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL).bits())
                != 0;
        let ok = !hung_up && drain(pad, &mut heard);
        if ok {
            pad.poll = Some(ring.poll(pad.device.as_fd(), PollFlags::IN.bits().into()));
        } else {
            tracing::debug!(pad = %pad.pad, "input-devices: gamepad gone");
            lost = Some(pads.open.remove(at).pad);
        }
    }
    raise(app, heard);
    if let Some(pad) = lost {
        app.signal(GamepadLost { pad });
    }
}

/// Read until the node is empty. False once it fails.
fn drain(pad: &mut Pad, heard: &mut Vec<(DeviceId, Change)>) -> bool {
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
            let changed = match event.destructure() {
                // 2 is the kernel's autorepeat.
                EventSummary::Key(_, code, value @ (0 | 1)) => {
                    pad.bindings.key(code.code(), value == 1)
                }
                EventSummary::AbsoluteAxis(_, axis, value) => pad.bindings.abs(axis.0, value),
                _ => continue,
            };
            let guide = |c: &Change| matches!(c, Change::Button(Button::Guide, _));
            let changed = changed.into_iter();
            let changed = changed.filter(|c| pad.emulated.is_none() || !guide(c));
            heard.extend(changed.map(|c| (pad.pad, c)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::tests::{emulated_elite, usb_keyboard};

    /// Its node isn't there to open, which leaves it known.
    #[test]
    fn an_emulated_pad_is_known_but_not_attached() {
        let mut app = App::new();
        app.add_module(RingModule::default())
            .init_resource::<InputDevices>()
            .init_resource::<Pads>();
        let node = emulated_elite(99930);
        assert!(take_emulated(&mut app, &node));
        assert!(take_emulated(&mut app, &node));
        assert!(!take_emulated(&mut app, &usb_keyboard(99931, 0)));
        assert_eq!(emulated_syspaths(&app), [node.syspath.as_str()]);
        assert!(!app.resource::<InputDevices>().has(Kind::Gamepad));
        assert!(forget_emulated(&mut app, &node.syspath));
        assert!(!forget_emulated(&mut app, &node.syspath));
    }
}
