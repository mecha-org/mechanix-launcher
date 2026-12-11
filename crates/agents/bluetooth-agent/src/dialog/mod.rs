//! The pairing dialog: a bottom sheet for bluetoothd's requests.
//!
//! Shown on [`PairingRequested`], hidden on [`PairingCancelled`] or once
//! answered. The device shows by its address and the Bluetooth icon
//! until [`PairingDevice`] gives its name and kind. What it shows follows
//! the request:
//!
//! - a PIN or passkey to enter: a field, sent with ✓ or Return;
//! - a code to confirm, a pairing or a service to allow: ✓ accepts;
//! - a code to type on the device: shown, with the keys typed so far.
//!
//! ✕ or dragging the sheet down rejects a request, or stops the pairing
//! whose code is shown ([`PairingAbort`]).
//!
//! It is a shell [`prompt`](::prompt): it takes the keyboard while shown,
//! and while it has the focus the compositor stacks the on-screen keyboard
//! over it. Asked for while another prompt shows, the request waits,
//! hidden, until [`PromptTurn`]; what it is told meanwhile is kept, and
//! shown then.

use ::prompt::{Owner, PromptTurn};
use mecha_wayland::prelude::*;

use crate::signals::{
    PairingAbort, PairingAnswer, PairingCancelled, PairingDevice, PairingRequested, PairingUpdated,
    Request, RequestKind,
};

mod prompt;
mod view;

use prompt::DeviceKind;
use view::{PairingDialog, PairingDialogBuilder};

const NAMESPACE: &str = "bluetooth-agent";

const ICON: u32 = 24;
/// The device icons: drawn on a 20 px grid, shown at that size.
const DEVICE_ICON: u32 = 20;
/// The header's icons (✕, ✓), and their tap area.
const HEADER_ICON: f32 = 20.0;

#[derive(Clone, Copy)]
struct Icons {
    close: SpriteId,
    confirm: SpriteId,
    warning: SpriteId,
    bluetooth: SpriteId,
    /// By [`DeviceKind`], in [`DeviceKind::ALL`]'s order.
    devices: [SpriteId; DeviceKind::ALL.len()],
}
impl Resource for Icons {}

impl Icons {
    /// The icon for bluetoothd's `Icon`; Bluetooth's for none, or one
    /// without its own.
    fn device(&self, icon: Option<&str>) -> SpriteId {
        icon.and_then(prompt::device_kind)
            .map_or(self.bluetooth, |kind| self.devices[kind as usize])
    }
}

fn device_svg(kind: DeviceKind) -> &'static [u8] {
    use assets::icons::devices::*;
    match kind {
        DeviceKind::Phone => PHONE,
        DeviceKind::Laptop => LAPTOP,
        DeviceKind::Headphones => HEADPHONES,
        DeviceKind::Speaker => SPEAKER,
        DeviceKind::Keyboard => KEYBOARD,
        DeviceKind::Mouse => MOUSE,
        DeviceKind::GameController => GAME_CONTROLLER,
        DeviceKind::Pen => PEN,
        DeviceKind::Display => DISPLAY,
        DeviceKind::Camera => CAMERA,
        DeviceKind::Printer => PRINTER,
    }
}

struct Dialog {
    view: Handle<PairingDialog>,
    /// The request shown. Holds no answer: what is typed stays in the
    /// field until sent.
    shown: Option<Request>,
    /// Why the typed answer was not sent.
    error: Option<&'static str>,
}
impl Resource for Dialog {}

impl Dialog {
    /// The request shown, if it is request `id`.
    fn request_mut(&mut self, id: u64) -> Option<&mut Request> {
        self.shown.as_mut().filter(|r| r.id == id)
    }
}

/// Spawn the dialog's window, hidden. Install before the keyboard.
pub(crate) fn install(app: &mut App) {
    if app.has_resource::<Dialog>() {
        return;
    }
    let icons = {
        let mut atlas = app.resource_mut::<Atlas>();
        let mut load = |svg, size, what| ::prompt::icon(&mut atlas, svg, size, what);
        Icons {
            close: load(assets::icons::CLEAR, HEADER_ICON as u32, "x"),
            confirm: load(assets::icons::CHECK, HEADER_ICON as u32, "check"),
            warning: load(assets::icons::WARNING, ICON, "warning"),
            bluetooth: load(assets::icons::bluetooth::DEFAULT, ICON, "bluetooth"),
            devices: DeviceKind::ALL.map(|kind| load(device_svg(kind), DEVICE_ICON, "device")),
        }
    };
    app.insert_resource(icons);
    let window = ::prompt::spawn(app, Owner::Bluetooth, NAMESPACE, true, false);
    let view = app.spawn(window, PairingDialogBuilder);
    app.insert_resource(Dialog {
        view,
        shown: None,
        error: None,
    });
    app.system(|app, e: &PairingRequested| {
        {
            let mut dialog = app.resource_mut::<Dialog>();
            dialog.shown = Some(e.0.clone());
            dialog.error = None;
        }
        if ::prompt::ask(app, Owner::Bluetooth) {
            refresh(app, true);
        }
    })
    .system(|app, e: &PromptTurn| {
        if e.0 == Owner::Bluetooth {
            refresh(app, true);
        }
    })
    .system(|app, e: &PairingUpdated| {
        let moved = {
            let mut dialog = app.resource_mut::<Dialog>();
            match dialog.request_mut(e.id).map(|r| &mut r.kind) {
                Some(RequestKind::DisplayPasskey { entered, .. }) => {
                    *entered = e.entered;
                    true
                }
                _ => false,
            }
        };
        if moved {
            refresh(app, false);
        }
    })
    .system(|app, e: &PairingDevice| {
        let named = {
            let mut dialog = app.resource_mut::<Dialog>();
            dialog
                .request_mut(e.id)
                .map(|r| r.device = e.device.clone())
                .is_some()
        };
        if named {
            refresh(app, false);
        }
    })
    .system(|app, e: &PairingCancelled| close(app, e.id))
    .system(|app, e: &PairingAnswer| close(app, e.id))
    .system(|app, e: &PairingAbort| close(app, e.id));
}

fn close(app: &mut App, id: u64) {
    {
        let mut dialog = app.resource_mut::<Dialog>();
        if dialog.request_mut(id).is_none() {
            return;
        }
        dialog.shown = None;
        dialog.error = None;
    }
    refresh(app, true);
    ::prompt::close(app, Owner::Bluetooth);
}

/// Redraw from the [`Dialog`]; `clear` empties the fields. Only with the
/// turn: a waiting request takes nothing.
fn refresh(app: &mut App, clear: bool) {
    if ::prompt::has_turn(app, Owner::Bluetooth) {
        let view = app.resource::<Dialog>().view;
        app.emit(Refresh { clear }, view);
    }
}

struct Refresh {
    clear: bool,
}
impl Event for Refresh {}

#[cfg(test)]
mod tests;
