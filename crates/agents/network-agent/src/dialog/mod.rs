//! The Wi-Fi password dialog: a bottom sheet for NetworkManager's
//! requests.
//!
//! Shown on [`SecretsRequested`], hidden on [`SecretsCancelled`] or once
//! answered. It shows the network's name and security, and a password
//! field, masked unless the eye shows it. When NetworkManager asks again
//! (the last password was wrong), it says so.
//!
//! ✓ or Return sends the password, if it fits the network's security
//! ([`password::check`]); otherwise the field says why. ✕ or dragging
//! the sheet down cancels. Either way [`SecretsAnswer`] goes out and the
//! dialog closes.
//!
//! The window is an overlay-layer `prompt` (mx_shell_surface_v1), above
//! every other shell window. It takes the keyboard while shown, and while
//! it has the focus the compositor stacks the on-screen keyboard over it.
//!
//! One system prompt shows at a time ([`prompt_queue`]): asked for while
//! another shows, the request waits with the window hidden until
//! [`PromptTurn`].

use mecha_wayland::prelude::*;
use prompt_queue::{Owner, PromptTurn};

use crate::signals::{Request, SecretsAnswer, SecretsCancelled, SecretsRequested};

mod password;
mod view;

use view::{PasswordDialog, PasswordDialogBuilder};

const NAMESPACE: &str = "network-agent";

const ALL_SIDES: Anchor = Anchor::from_bits_truncate(
    Anchor::TOP.bits() | Anchor::BOTTOM.bits() | Anchor::LEFT.bits() | Anchor::RIGHT.bits(),
);

const ICON: u32 = 24;
/// The header's icons (✕, ✓), and their tap area.
const HEADER_ICON: f32 = 20.0;

#[derive(Clone, Copy)]
struct Icons {
    close: SpriteId,
    confirm: SpriteId,
    show: SpriteId,
    hide: SpriteId,
    warning: SpriteId,
    wifi: SpriteId,
}
impl Resource for Icons {}

/// The request shown.
struct Shown {
    id: u64,
    request: Request,
}

struct Dialog {
    window: NodeId,
    view: Handle<PasswordDialog>,
    /// Holds no password: what is typed stays in the field until sent.
    shown: Option<Shown>,
    /// What the field says is wrong, if anything.
    error: Option<&'static str>,
    /// The request shown has the prompt's turn: the window shows. Without
    /// it, the request waits, hidden.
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
        tracing::error!("network: the {what} icon did not load: {e:?}");
        atlas
            .insert(Class::Icon, &NO_ICON)
            .expect("an empty icon always inserts")
    })
}

/// Spawn the dialog's window, hidden. Install before the keyboard.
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
            show: load(assets::icons::EYE, ICON, "eye"),
            hide: load(assets::icons::EYE_SLASH, ICON, "eye-slash"),
            warning: load(assets::icons::WARNING, ICON, "warning"),
            wifi: load(assets::icons::wifi::HIGH, ICON, "wifi"),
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
    let view = app.spawn(window, PasswordDialogBuilder);
    app.insert_resource(Dialog {
        window,
        view,
        shown: None,
        error: None,
        turn: false,
    });
    set_hidden(app, true);
    prompt_queue::install(app);
    app.system(|app, e: &SecretsRequested| {
        {
            let mut dialog = app.resource_mut::<Dialog>();
            dialog.error = e.request.retry.then_some(password::WRONG);
            dialog.shown = Some(Shown {
                id: e.id,
                request: e.request.clone(),
            });
        }
        if prompt_queue::request(app, Owner::Network) {
            take_turn(app);
        }
    })
    .system(|app, e: &PromptTurn| {
        if e.0 != Owner::Network {
            return;
        }
        if app.resource::<Dialog>().shown.is_some() {
            take_turn(app);
        } else {
            prompt_queue::release(app, Owner::Network);
        }
    })
    .system(|app, e: &SecretsCancelled| close(app, e.id))
    .system(|app, e: &SecretsAnswer| close(app, e.id));
}

/// The request waiting has its turn: show it, as it stands now.
fn take_turn(app: &mut App) {
    app.resource_mut::<Dialog>().turn = true;
    set_hidden(app, false);
    refresh(app);
}

fn close(app: &mut App, id: u64) {
    let turn = {
        let mut dialog = app.resource_mut::<Dialog>();
        if dialog.shown.as_ref().is_none_or(|s| s.id != id) {
            return;
        }
        dialog.shown = None;
        dialog.error = None;
        dialog.turn
    };
    if turn {
        refresh(app);
        set_hidden(app, true);
        app.resource_mut::<Dialog>().turn = false;
    }
    // Shown, the next prompt's turn; waiting, out of line.
    prompt_queue::release(app, Owner::Network);
}

/// Redraw from the [`Dialog`], the field emptied. Only with the turn: a
/// waiting request takes nothing.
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

/// Redraw the view, its field emptied.
struct Refresh;
impl Event for Refresh {}

#[cfg(test)]
mod tests;
