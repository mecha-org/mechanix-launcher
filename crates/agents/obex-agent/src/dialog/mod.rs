//! The receive dialog: a bottom sheet asking to accept a pushed file.
//!
//! Shown on [`PushRequested`], hidden on [`PushCancelled`] or once
//! answered. It shows the device sending, by its address and the
//! Bluetooth icon until [`PushDevice`] gives its name and kind, and below
//! it the file's name and size. ✓ accepts, ✕ or dragging the sheet down
//! declines.
//!
//! The window is an overlay-layer `prompt` (mx_shell_surface_v1), above
//! every other shell window, and takes the keyboard while shown.
//!
//! One system prompt shows at a time ([`prompt_queue`]): asked for while
//! another shows, the push waits with the window hidden until
//! [`PromptTurn`].

use bluetooth_agent::DeviceKind;
use mecha_wayland::prelude::*;
use prompt_queue::{Owner, PromptTurn};

use crate::signals::{PushAnswer, PushCancelled, PushDevice, PushRequested, Request};

mod prompt;
mod view;

use view::{ReceiveDialog, ReceiveDialogBuilder};

const NAMESPACE: &str = "obex-agent";

const ALL_SIDES: Anchor = Anchor::from_bits_truncate(
    Anchor::TOP.bits() | Anchor::BOTTOM.bits() | Anchor::LEFT.bits() | Anchor::RIGHT.bits(),
);

const ICON: u32 = 24;
/// The device icons: drawn on a 20 px grid, shown at that size.
const DEVICE_ICON: u32 = 20;
/// The header's icons (✕, ✓), and their tap area.
const HEADER_ICON: f32 = 20.0;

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
    window: NodeId,
    view: Handle<ReceiveDialog>,
    /// The push shown.
    shown: Option<Request>,
    /// The push shown has the prompt's turn: the window shows. Without
    /// it, the push waits, hidden.
    turn: bool,
}
impl Resource for Dialog {}

/// An icon that draws nothing: in place of one that did not load.
const NO_ICON: Bitmap = Bitmap {
    width: 0,
    height: 0,
    format: Format::R8,
    pixels: Vec::new(),
};

/// `svg` as an icon `size` pixels high. One that does not load is left
/// blank, and logged: the dialog still asks without it.
fn load_icon(atlas: &mut Atlas, svg: &'static [u8], size: u32, what: &str) -> SpriteId {
    atlas.insert_svg(svg, size).unwrap_or_else(|e| {
        tracing::error!("obex: the {what} icon did not load: {e:?}");
        atlas
            .insert(Class::Icon, &NO_ICON)
            .expect("an empty icon always inserts")
    })
}

/// Spawn the dialog's window, hidden.
pub(crate) fn install(app: &mut App) {
    if app.has_resource::<Dialog>() {
        return;
    }
    let icons = {
        let mut atlas = app.resource_mut::<Atlas>();
        let mut load = |svg, size, what| load_icon(&mut atlas, svg, size, what);
        Icons {
            close: load(assets::icons::CLEAR, HEADER_ICON as u32, "x"),
            confirm: load(assets::icons::CHECK, HEADER_ICON as u32, "check"),
            bluetooth: load(assets::icons::bluetooth::DEFAULT, ICON, "bluetooth"),
            devices: DeviceKind::ALL.map(|kind| load(kind.svg(), DEVICE_ICON, "device")),
        }
    };
    app.insert_resource(icons);
    let root = app.root();
    let role = Role::Layer(LayerRole {
        layer: Layer::Overlay,
        anchor: ALL_SIDES,
        // Over the zones others reserve: the backdrop dims the status bar.
        exclusive_zone: -1,
        namespace: NAMESPACE.into(),
        // The keyboard is its while shown; hidden, it takes nothing.
        keyboard_interactivity: KeyboardInteractivity::Exclusive,
        shell_role: Some(ShellRole::Prompt),
    });
    let window = app
        .spawn_with(
            root,
            window()
                .title(NAMESPACE)
                .layout(LayoutStyle::default())
                .clear(Color::TRANSPARENT),
            (role,),
        )
        .id();
    let view = app.spawn(window, ReceiveDialogBuilder);
    app.insert_resource(Dialog {
        window,
        view,
        shown: None,
        turn: false,
    });
    set_hidden(app, true);
    prompt_queue::install(app);
    app.system(|app, e: &PushRequested| {
        app.resource_mut::<Dialog>().shown = Some(e.0.clone());
        if prompt_queue::request(app, Owner::Obex) {
            take_turn(app);
        }
    })
    .system(|app, e: &PromptTurn| {
        if e.0 != Owner::Obex {
            return;
        }
        if app.resource::<Dialog>().shown.is_some() {
            take_turn(app);
        } else {
            prompt_queue::release(app, Owner::Obex);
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
            refresh(app);
        }
    })
    .system(|app, e: &PushCancelled| close(app, e.id))
    .system(|app, e: &PushAnswer| close(app, e.id));
}

/// The push waiting has its turn: show it.
fn take_turn(app: &mut App) {
    app.resource_mut::<Dialog>().turn = true;
    set_hidden(app, false);
    refresh(app);
}

fn close(app: &mut App, id: u64) {
    let turn = {
        let mut dialog = app.resource_mut::<Dialog>();
        if dialog.shown.as_ref().is_none_or(|r| r.id != id) {
            return;
        }
        dialog.shown = None;
        dialog.turn
    };
    if turn {
        refresh(app);
        set_hidden(app, true);
        app.resource_mut::<Dialog>().turn = false;
    }
    // Shown, the next prompt's turn; waiting, out of line.
    prompt_queue::release(app, Owner::Obex);
}

/// Redraw from the [`Dialog`]. Only with the turn: a waiting push takes
/// nothing.
fn refresh(app: &mut App) {
    let (turn, view) = {
        let dialog = app.resource::<Dialog>();
        (dialog.turn, dialog.view)
    };
    if turn {
        app.emit(Refresh, view);
    }
}

/// Hide or show the dialog's window, keeping its surface.
fn set_hidden(app: &mut App, hidden: bool) {
    if !app.has_resource::<Surfaces>() || !app.has_resource::<Wayland>() {
        return;
    }
    let window = app.resource::<Dialog>().window;
    let (mut surfaces, mut wl) = app.query::<(ResMut<Surfaces>, ResMut<Wayland>)>();
    surfaces.set_hidden(window, hidden, &mut wl);
}

struct Refresh;
impl Event for Refresh {}

#[cfg(test)]
mod tests;
