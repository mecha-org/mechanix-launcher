//! Gamepad buttons, read from each pad's evdev node beside whoever else
//! reads it (a game): never grabbed, so the pad works in the game as ever,
//! and the shell hears Guide even over a fullscreen one.
//!
//! - A pad's node is opened read-only once it is attached; the session's
//!   user may, by udev's `uaccess`. One that won't open is logged, and stays
//!   attached without buttons.
//! - A poll is kept armed on the ring; each readiness drains the node with
//!   `evdev`, which resyncs after the kernel drops events.
//! - Its buttons map by the SDL mapping [`GamepadMappings`] has for its
//!   [`Guid`], through SDL's indices on it ([`layout`]); with none, by the
//!   kernel's gamepad layout, which the in-kernel drivers (xpad,
//!   hid-playstation, hid-nintendo, hid-microsoft) follow. A pad off that
//!   layout with no mapping is logged with its GUID, for one to be written.
//! - Its axes come as [`GamepadAxis`]: sticks and analog triggers, which
//!   are buttons too, pressed past halfway.
//! - The mappings changing maps every pad again; what it held is let go,
//!   its axes centred.

mod bindings;
mod guid;
mod layout;
mod mapping;
mod mappings;

use std::io;
use std::os::fd::AsFd;

use app::prelude::*;
use evdev::EventSummary;
use ring::prelude::*;
use rustix::event::PollFlags;
use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;

pub use guid::Guid;
pub use mapping::{Mapping, MappingError, parse_mappings};
pub use mappings::{DATABASE, GamepadMappings, MappingLayer};

use crate::types::{DeviceId, GamepadAxis, GamepadButton, InputDevices, Kind};
use bindings::{Bindings, Change};
use layout::Layout;

/// One pad node being read.
struct Pad {
    pad: DeviceId,
    syspath: String,
    device: evdev::Device,
    poll: Option<Token>,
    guid: Guid,
    /// Its key and absolute axis codes, and each axis's range.
    keys: Vec<u16>,
    abs: Vec<(u16, (i32, i32))>,
    bindings: Bindings,
    /// The mapping it is bound by (`None` for the kernel's layout), once
    /// bound.
    mapped: Option<Option<(Mapping, MappingLayer)>>,
}

impl Pad {
    fn new(pad: DeviceId, syspath: String, device: evdev::Device) -> Self {
        let id = device.input_id();
        let guid = Guid::evdev(
            id.bus_type().0,
            id.vendor(),
            id.product(),
            id.version(),
            device.name().unwrap_or_default(),
        );
        let keys = device
            .supported_keys()
            .map(|k| k.iter().map(|k| k.code()).collect())
            .unwrap_or_default();
        let abs = device
            .get_absinfo()
            .map(|a| {
                a.map(|(code, info)| (code.0, (info.minimum(), info.maximum())))
                    .collect()
            })
            .unwrap_or_default();
        Pad {
            pad,
            syspath,
            device,
            poll: None,
            guid,
            keys,
            abs,
            bindings: Bindings::default(),
            mapped: None,
        }
    }

    /// Bind it as `mappings` has it, unless it is already; the buttons
    /// let go of and axes centred on the way.
    fn map(&mut self, mappings: &GamepadMappings) -> Vec<Change> {
        let found = mappings
            .find(self.guid)
            .map(|(mapping, layer)| (mapping.clone(), layer));
        if self.mapped.as_ref() == Some(&found) {
            return Vec::new();
        }
        let released = self.bindings.release();
        let abs = self.abs.iter().map(|a| a.0);
        let layout = Layout::new(self.keys.iter().copied(), abs);
        let range = |code| self.abs.iter().find(|a| a.0 == code).map(|a| a.1);
        let (pad, guid) = (self.pad, self.guid);
        self.bindings = match &found {
            Some((mapping, layer)) => {
                tracing::info!(%pad, %guid, ?layer, name = mapping.name, "input-devices: gamepad mapped");
                Bindings::sdl(mapping, &layout, range)
            }
            None if Bindings::on_kernel_layout(&self.keys) => {
                tracing::info!(%pad, %guid, "input-devices: gamepad on the kernel's layout");
                Bindings::kernel(range)
            }
            // Its codes mean what its driver says: guessed, a right stick
            // on ABS_Z would come as a trigger.
            None => {
                tracing::warn!(%pad, %guid, "input-devices: gamepad off the kernel's layout and no mapping for it: nothing from it until an SDL mapping names its GUID");
                Bindings::default()
            }
        };
        self.mapped = Some(found);
        released
    }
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
    let (mut pads, mut ring, mappings) =
        app.query::<(ResMut<Pads>, ResMut<Ring>, Res<GamepadMappings>)>();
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
                tracing::debug!(%pad, devnode, "input-devices: reading gamepad");
                let mut new = Pad::new(pad, syspath, device);
                new.map(mappings);
                new.poll = Some(ring.poll(new.device.as_fd(), PollFlags::IN.bits().into()));
                pads.0.push(new);
            }
            Err(error) => {
                tracing::warn!(%pad, devnode, %error, "input-devices: gamepad won't open, no buttons from it");
            }
        }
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
    raise(app, heard);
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

/// The mappings changed: map every pad again.
pub(crate) fn on_mappings(app: &mut App, _: &OnChanged<GamepadMappings>) {
    let mut heard = Vec::new();
    {
        let (mut pads, mappings) = app.query::<(ResMut<Pads>, Res<GamepadMappings>)>();
        for pad in &mut pads.0 {
            let id = pad.pad;
            heard.extend(pad.map(mappings).into_iter().map(|c| (id, c)));
        }
    }
    raise(app, heard);
}
