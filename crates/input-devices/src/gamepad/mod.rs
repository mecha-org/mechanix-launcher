//! Gamepad buttons, read from each pad's evdev node beside whoever else
//! reads it (a game): never grabbed, so the pad works in the game as ever,
//! and the shell hears Guide even over a fullscreen one. Not the pads that
//! InputPlumber reads: they are [`crate::inputplumber`]'s.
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

use crate::types::{DeviceId, GamepadAxis, GamepadButton, GamepadLost, InputDevices, Kind};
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
fn bind(pad: &Hardware) -> Bindings {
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
}

#[derive(Default)]
pub(crate) struct Pads {
    open: Vec<Pad>,
    /// The nodes InputPlumber reads, by kernel name (`event5`): it may have
    /// moved them out of `/dev/input`.
    inputplumbers: Vec<String>,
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

/// Read every gamepad node attached that is ours to read, and stop reading
/// the others.
pub(crate) fn sync(app: &mut App) {
    let inputplumbers = &app.resource::<Pads>().inputplumbers;
    let wanted: Vec<(DeviceId, String, Option<String>)> = app
        .resource::<InputDevices>()
        .iter()
        .flat_map(|e| {
            e.nodes
                .iter()
                .filter(|n| n.kind == Kind::Gamepad)
                .filter(|n| !inputplumbers.iter().any(|i| i == kernel_name(&n.syspath)))
                .map(move |n| (e.id, n.syspath.clone(), n.devnode.clone()))
        })
        .collect();
    let (mut pads, mut ring) = app.query::<(ResMut<Pads>, ResMut<Ring>)>();
    let mut lost = Vec::new();
    pads.open.retain_mut(|p| {
        let keep = wanted.iter().any(|w| w.0 == p.pad && w.1 == p.syspath);
        if !keep {
            lost.push(p.pad);
            if let Some(token) = p.poll.take() {
                ring.abandon(token);
            }
        }
        keep
    });
    for (pad, syspath, devnode) in wanted {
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
                    bindings: bind(&Hardware::of(&device)),
                    device,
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
            heard.extend(changed.into_iter().map(|c| (pad.pad, c)));
        }
    }
}
