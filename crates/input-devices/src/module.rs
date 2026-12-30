//! [`InputDevicesModule`]: udev's nodes, classified and grouped into
//! [`InputDevices`], with their changes raised and their pads read.

use app::prelude::*;
use ring::prelude::*;
use rustix::event::PollFlags;

use crate::classify::{NodeInfo, classify, physical_key};
use crate::gamepad::{self, Pads};
use crate::registry::Change;
use crate::source::{Seen, Source};
use crate::types::{DeviceAttached, DeviceDetached, InputDevices};

struct Monitor {
    source: Source,
    poll: Option<Token>,
}
impl Resource for Monitor {}

/// Install after `RingModule`. Without udev (logged), [`InputDevices`] stays
/// empty.
pub struct InputDevicesModule;

impl Module for InputDevicesModule {
    fn install(self, app: &mut App) {
        if app.has_resource::<InputDevices>() {
            return;
        }
        app.init_resource::<InputDevices>();
        app.init_resource::<Pads>();
        let source = match Source::new() {
            Ok(source) => source,
            Err(error) => {
                tracing::warn!(%error, "input-devices: no udev monitor, none tracked");
                return;
            }
        };
        let poll = Some(arm(&mut app.resource_mut::<Ring>(), &source));
        app.insert_resource(Monitor { source, poll });
        // What is attached at startup is no news: it is in `InputDevices`,
        // and raises no `DeviceAttached`.
        rescan(app, false);
        app.system(on_io).system(gamepad::on_io);
    }
}

fn arm(ring: &mut Ring, source: &Source) -> Token {
    ring.poll(source.fd(), PollFlags::IN.bits().into())
}

fn on_io(app: &mut App, e: &IoEvent) {
    if app.resource::<Monitor>().poll != Some(e.token) {
        return;
    }
    app.resource_mut::<Ring>().finish(e.token);
    app.resource_mut::<Monitor>().poll = None;
    if e.result < 0 {
        tracing::warn!(
            errno = -e.result,
            "input-devices: udev monitor failed, no longer tracking"
        );
        return;
    }
    let seen = app.resource::<Monitor>().source.receive();
    for seen in seen {
        match seen {
            Seen::Present(node) => present(app, node, true),
            Seen::Removed(syspath) => removed(app, &syspath, true),
        }
    }
    // An overrun: events were lost.
    if e.result & i32::from(PollFlags::ERR.bits()) != 0 {
        tracing::info!("input-devices: udev monitor overran, rescanning");
        rescan(app, true);
    }
    let poll = {
        let (monitor, mut ring) = app.query::<(Res<Monitor>, ResMut<Ring>)>();
        arm(&mut ring, &monitor.source)
    };
    app.resource_mut::<Monitor>().poll = Some(poll);
}

/// Take in every node there now, and forget the ones that went.
fn rescan(app: &mut App, announce: bool) {
    let nodes = match app.resource::<Monitor>().source.scan() {
        Ok(nodes) => nodes,
        Err(error) => {
            tracing::warn!(%error, "input-devices: udev scan failed");
            return;
        }
    };
    let mut known = app.resource::<InputDevices>().syspaths();
    known.extend(gamepad::emulated_syspaths(app));
    for gone in known
        .iter()
        .filter(|k| !nodes.iter().any(|n| &n.syspath == *k))
    {
        removed(app, gone, announce);
    }
    for node in nodes {
        present(app, node, announce);
    }
}

fn present(app: &mut App, node: NodeInfo, announce: bool) {
    if gamepad::take_emulated(app, &node) {
        return;
    }
    let kind = classify(&node);
    let key = physical_key(&node);
    let known = app
        .resource::<InputDevices>()
        .node(&node.syspath)
        .map(|(k, kind)| (k.to_owned(), kind));
    let changes = match (kind, known) {
        (None, None) => return,
        (Some(kind), Some((k, was))) if k == key && was == kind => {
            // It may be ours to open now, as once InputPlumber lets go of it.
            gamepad::sync(app);
            return;
        }
        (None, Some(_)) => app
            .resource_mut::<InputDevices>()
            .forget_node(&node.syspath),
        (Some(kind), _) => app
            .resource_mut::<InputDevices>()
            .add_node(&node, key, kind),
    };
    apply(app, changes, announce);
}

fn removed(app: &mut App, syspath: &str, announce: bool) {
    if gamepad::forget_emulated(app, syspath) {
        return;
    }
    if app.resource::<InputDevices>().node(syspath).is_none() {
        return;
    }
    let changes = app.resource_mut::<InputDevices>().forget_node(syspath);
    apply(app, changes, announce);
}

fn apply(app: &mut App, changes: Vec<Change>, announce: bool) {
    for change in changes {
        match change {
            Change::Attached(device, kind) => {
                tracing::info!(
                    id = %device.id,
                    name = device.name,
                    ?kind,
                    bus = ?device.bus,
                    "input-devices: {:04x}:{:04x} attached",
                    device.vendor,
                    device.product,
                );
                if announce {
                    app.signal(DeviceAttached { device, kind });
                }
            }
            Change::Detached(device, kind) => {
                tracing::info!(id = %device.id, name = device.name, ?kind, "input-devices: detached");
                if announce {
                    app.signal(DeviceDetached { device, kind });
                }
            }
        }
    }
    gamepad::sync(app);
}
