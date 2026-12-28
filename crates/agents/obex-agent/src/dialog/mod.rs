//! The receive dialog: a bottom sheet asking to accept a pushed file.
//!
//! Shown on [`PushRequested`], hidden on [`PushCancelled`] or once
//! answered. It shows the device sending, by its address and the
//! Bluetooth icon until [`PushDevice`] gives its name and kind, and below
//! it the file's name and size. ✓ accepts, ✕ or dragging the sheet down
//! declines. By key, it starts on ✕, and Back declines too.
//!
//! It is a shell [`prompt`](::prompt): it takes the keyboard while shown.
//! Asked for while another prompt shows, the push waits, hidden, until
//! [`PromptTurn`].

use ::prompt::{Owner, PromptTurn};
use bluetooth_agent::DeviceKind;
use mecha_wayland::prelude::*;

use crate::signals::{PushAnswer, PushCancelled, PushDevice, PushRequested, Request};

mod prompt;
mod view;

use view::{ReceiveDialog, ReceiveDialogBuilder};

const NAMESPACE: &str = "obex-agent";

const ICON: u32 = 24;
/// The device icons: drawn on a 20 px grid, shown at that size.
const DEVICE_ICON: u32 = 20;

#[derive(Clone, Copy)]
struct Icons {
    close: SpriteId,
    confirm: SpriteId,
    bluetooth: SpriteId,
    /// By [`DeviceKind`], in [`DeviceKind::ALL`]'s order.
    devices: [SpriteId; DeviceKind::ALL.len()],
}
impl Resource for Icons {}

impl Icons {
    /// The icon for bluetoothd's `Icon`; Bluetooth's for none, or one
    /// without its own.
    fn device(&self, icon: Option<&str>) -> SpriteId {
        icon.and_then(DeviceKind::from_icon)
            .map_or(self.bluetooth, |kind| self.devices[kind as usize])
    }
}

struct Dialog {
    view: Handle<ReceiveDialog>,
    /// The push shown.
    shown: Option<Request>,
}
impl Resource for Dialog {}

/// Spawn the dialog's window, hidden. Install before the keyboard.
pub(crate) fn install(app: &mut App) {
    if app.has_resource::<Dialog>() {
        return;
    }
    let icons = {
        let mut atlas = app.resource_mut::<Atlas>();
        let mut load = |svg, size, what| ::prompt::icon(&mut atlas, svg, size, what);
        Icons {
            close: load(assets::icons::CLEAR, ::prompt::sheet::HEADER_ICON, "x"),
            confirm: load(assets::icons::CHECK, ::prompt::sheet::HEADER_ICON, "check"),
            bluetooth: load(assets::icons::bluetooth::DEFAULT, ICON, "bluetooth"),
            devices: DeviceKind::ALL.map(|kind| load(kind.svg(), DEVICE_ICON, "device")),
        }
    };
    app.insert_resource(icons);
    let window = ::prompt::spawn(app, Owner::Obex, NAMESPACE, false);
    let view = app.spawn(window, ReceiveDialogBuilder);
    app.insert_resource(Dialog { view, shown: None });
    app.system(|app, e: &PushRequested| {
        app.resource_mut::<Dialog>().shown = Some(e.0.clone());
        if ::prompt::ask(app, Owner::Obex) {
            refresh(app, true);
        }
    })
    .system(|app, e: &PromptTurn| {
        if e.0 == Owner::Obex {
            refresh(app, true);
        }
    })
    .system(|app, e: &PushDevice| {
        let named = {
            let mut dialog = app.resource_mut::<Dialog>();
            dialog
                .shown
                .as_mut()
                .filter(|r| r.id == e.id)
                .map(|r| r.device = Some(e.device.clone()))
                .is_some()
        };
        if named {
            refresh(app, false);
        }
    })
    .system(|app, e: &PushCancelled| close(app, e.id))
    .system(|app, e: &PushAnswer| close(app, e.id));
}

fn close(app: &mut App, id: u64) {
    {
        let mut dialog = app.resource_mut::<Dialog>();
        if dialog.shown.as_ref().is_none_or(|r| r.id != id) {
            return;
        }
        dialog.shown = None;
    }
    refresh(app, false);
    ::prompt::close(app, Owner::Obex);
}

/// Redraw from the [`Dialog`]. Only with the turn: a waiting push takes
/// nothing. `new`: the push only now shows.
fn refresh(app: &mut App, new: bool) {
    if ::prompt::has_turn(app, Owner::Obex) {
        let view = app.resource::<Dialog>().view;
        app.emit(Refresh { new }, view);
    }
}

struct Refresh {
    new: bool,
}
impl Event for Refresh {}

#[cfg(test)]
mod tests;
