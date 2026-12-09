//! The prompt's dialog: a bottom sheet asking what the client asks.
//!
//! Shown on [`PromptShown`], closed on [`PromptClosed`]. It shows the
//! prompt's message as its title and its description under it, then:
//!
//! - for a password, the field; for a new one, a second field to type it
//!   again, the two compared here before anything is sent;
//! - the prompt's warning (the last password was wrong), under the fields;
//! - the client's checkbox, if it has one.
//!
//! ✓ or Return answers: the password, or yes. ✕ or dragging the sheet
//! down answers no, and the sheet goes. After a password or a yes the
//! sheet stays, waiting, until the client prompts again (the password was
//! wrong) or stops. Either way [`PromptAnswered`] goes out.
//!
//! It is a shell [`prompt`]: it takes the keyboard while shown,
//! and while it has the focus the compositor stacks the on-screen keyboard
//! over it. Asked for while another prompt shows, it waits, hidden, until
//! [`PromptTurn`].
//!
//! The client's labels for going ahead and backing out aren't shown: ✓
//! and ✕ stand for them, as in every shell prompt.

use ::prompt::{Owner, PromptTurn};
use mecha_wayland::prelude::*;

use crate::signals::{Answer, Kind, PromptAnswered, PromptClosed, PromptShown, Properties};

mod view;

use view::{KeyringDialog, KeyringDialogBuilder};

const NAMESPACE: &str = "keyring-prompter";

const ICON: u32 = 24;
/// The header's icons (✕, ✓), and their tap area.
const HEADER_ICON: f32 = 20.0;
/// The checkbox's tick.
const TICK: u32 = 16;

#[derive(Clone, Copy)]
struct Icons {
    close: SpriteId,
    confirm: SpriteId,
    show: SpriteId,
    hide: SpriteId,
    tick: SpriteId,
}
impl Resource for Icons {}

/// The prompt shown.
struct Shown {
    id: u64,
    kind: Kind,
    properties: Properties,
    /// Answered with a password or yes: the sheet waits for the client.
    waiting: bool,
}

struct Dialog {
    view: Handle<KeyringDialog>,
    shown: Option<Shown>,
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
            close: load(assets::icons::CLEAR, HEADER_ICON as u32, "x"),
            confirm: load(assets::icons::CHECK, HEADER_ICON as u32, "check"),
            show: load(assets::icons::EYE, ICON, "eye"),
            hide: load(assets::icons::EYE_SLASH, ICON, "eye-slash"),
            tick: load(assets::icons::CHECK, TICK, "tick"),
        }
    };
    app.insert_resource(icons);
    let window = ::prompt::spawn(app, Owner::Keyring, NAMESPACE, true);
    let view = app.spawn(window, KeyringDialogBuilder);
    app.insert_resource(Dialog { view, shown: None });
    app.system(|app, e: &PromptShown| {
        app.resource_mut::<Dialog>().shown = Some(Shown {
            id: e.id,
            kind: e.kind,
            properties: e.properties.clone(),
            waiting: false,
        });
        if ::prompt::ask(app, Owner::Keyring) {
            refresh(app, true);
        }
    })
    .system(|app, e: &PromptTurn| {
        if e.0 == Owner::Keyring {
            refresh(app, true);
        }
    })
    .system(|app, e: &PromptClosed| close(app, e.id))
    .system(|app, e: &PromptAnswered| {
        if matches!(e.answer, Answer::No) {
            close(app, e.id);
            return;
        }
        let waits = {
            let mut dialog = app.resource_mut::<Dialog>();
            dialog
                .shown
                .as_mut()
                .filter(|s| s.id == e.id)
                .map(|s| s.waiting = true)
                .is_some()
        };
        if waits {
            refresh(app, false);
        }
    });
}

/// Prompt `id` is over, or answered no: the sheet goes, its fields
/// wiped.
fn close(app: &mut App, id: u64) {
    {
        let mut dialog = app.resource_mut::<Dialog>();
        if dialog.shown.as_ref().is_none_or(|s| s.id != id) {
            return;
        }
        dialog.shown = None;
    }
    refresh(app, true);
    ::prompt::close(app, Owner::Keyring);
}

/// Redraw from the [`Dialog`]; `clear` wipes the fields. Only with the
/// turn: a waiting prompt takes nothing, the keyboard focus least of all.
fn refresh(app: &mut App, clear: bool) {
    if ::prompt::has_turn(app, Owner::Keyring) {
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
