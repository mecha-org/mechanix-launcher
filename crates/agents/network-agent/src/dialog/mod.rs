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
//! It is a shell [`prompt`]: it takes the keyboard while shown, and while
//! it has the focus the compositor stacks the on-screen keyboard over it.
//! Asked for while another prompt shows, the request waits, hidden, until
//! [`PromptTurn`].

use mecha_wayland::prelude::*;
use prompt::{Owner, PromptTurn};

use crate::signals::{Request, SecretsAnswer, SecretsCancelled, SecretsRequested};

mod password;
mod view;

use view::{PasswordDialog, PasswordDialogBuilder};

const NAMESPACE: &str = "network-agent";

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
    view: Handle<PasswordDialog>,
    /// Holds no password: what is typed stays in the field until sent.
    shown: Option<Shown>,
    /// What the field says is wrong, if anything.
    error: Option<&'static str>,
}
impl Resource for Dialog {}

/// Spawn the dialog's window, hidden. Install before the keyboard.
pub(crate) fn install(app: &mut App) {
    if app.has_resource::<Dialog>() {
        return;
    }
    let icons = {
        let mut atlas = app.resource_mut::<Atlas>();
        let mut load = |svg, size, what| prompt::icon(&mut atlas, svg, size, what);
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
    let window = prompt::spawn(app, Owner::Network, NAMESPACE, true);
    let view = app.spawn(window, PasswordDialogBuilder);
    app.insert_resource(Dialog {
        view,
        shown: None,
        error: None,
    });
    app.system(|app, e: &SecretsRequested| {
        {
            let mut dialog = app.resource_mut::<Dialog>();
            dialog.error = e.request.retry.then_some(password::WRONG);
            dialog.shown = Some(Shown {
                id: e.id,
                request: e.request.clone(),
            });
        }
        if prompt::ask(app, Owner::Network) {
            refresh(app);
        }
    })
    .system(|app, e: &PromptTurn| {
        if e.0 == Owner::Network {
            refresh(app);
        }
    })
    .system(|app, e: &SecretsCancelled| close(app, e.id))
    .system(|app, e: &SecretsAnswer| close(app, e.id));
}

fn close(app: &mut App, id: u64) {
    {
        let mut dialog = app.resource_mut::<Dialog>();
        if dialog.shown.as_ref().is_none_or(|s| s.id != id) {
            return;
        }
        dialog.shown = None;
        dialog.error = None;
    }
    refresh(app);
    prompt::close(app, Owner::Network);
}

/// Redraw from the [`Dialog`], the field emptied. Only with the turn: a
/// waiting request takes nothing.
fn refresh(app: &mut App) {
    if prompt::has_turn(app, Owner::Network) {
        let view = app.resource::<Dialog>().view;
        app.emit(Refresh, view);
    }
}

/// Redraw the view, its field emptied.
struct Refresh;
impl Event for Refresh {}

#[cfg(test)]
mod tests;
