//! Asking before a force close: the skull doesn't kill an app at once, it
//! asks first, as a shell [`prompt`] ([`Owner::ForceClose`]): an app
//! killed loses whatever it hasn't saved. ✓ goes ahead, by
//! [`ForceConfirmed`] to the app's card; ✕ leaves the app be.
//!
//! The question names the card's app, by its key rather than its node:
//! the cards are rebuilt as the running apps change. An app gone by the
//! answer is left alone.

use mecha_wayland::prelude::*;
use prompt::question::{Answered, Ask, Dismissed, HEADER_ICON, Question, QuestionBuilder};
use prompt::{Owner, PromptTurn};

use crate::card::{Card, CardKey};

const NAMESPACE: &str = "force-close";

/// Ask whether to force close the app of the card with `key`, `name`.
pub(crate) struct ConfirmForceClose {
    pub key: CardKey,
    pub name: String,
}
impl Signal for ConfirmForceClose {}

/// The user said yes: force close the card's app.
pub(crate) struct ForceConfirmed;
impl Event for ForceConfirmed {}

struct Confirm {
    view: Handle<Question>,
    /// The app asked about, and its name.
    asked: Option<(CardKey, String)>,
}
impl Resource for Confirm {}

/// Spawn the prompt's window, hidden. Safe to call more than once.
pub(crate) fn install(app: &mut App) {
    if app.has_resource::<Confirm>() {
        return;
    }
    let (close, confirm) = {
        let mut atlas = app.resource_mut::<Atlas>();
        (
            prompt::icon(&mut atlas, assets::icons::CLEAR, HEADER_ICON, "x"),
            prompt::icon(&mut atlas, assets::icons::CHECK, HEADER_ICON, "check"),
        )
    };
    let window = prompt::spawn(app, Owner::ForceClose, NAMESPACE, false, true);
    let view = app.spawn(
        window,
        QuestionBuilder {
            owner: Owner::ForceClose,
            close,
            confirm,
        },
    );
    app.insert_resource(Confirm { view, asked: None });
    app.system(|app, e: &ConfirmForceClose| {
        app.resource_mut::<Confirm>().asked = Some((e.key.clone(), e.name.clone()));
        if prompt::ask(app, Owner::ForceClose) {
            ask(app);
        }
    })
    .system(|app, e: &PromptTurn| {
        if e.0 == Owner::ForceClose {
            ask(app);
        }
    })
    .system(|app, e: &Answered| answered(app, e.owner, e.yes))
    // Giving up on the scrim defaults to no, as ✕ does.
    .system(|app, e: &Dismissed| answered(app, e.owner, false));
}

fn answered(app: &mut App, owner: Owner, yes: bool) {
    if owner != Owner::ForceClose {
        return;
    }
    let Some((key, _)) = app.resource_mut::<Confirm>().asked.take() else {
        return;
    };
    prompt::close(app, Owner::ForceClose);
    if !yes {
        return;
    }
    let card = app
        .widgets::<Card>()
        .find(|(_, c)| *c.key() == key)
        .map(|(id, _)| id);
    if let Some(card) = card {
        app.emit(ForceConfirmed, card);
    }
}

fn ask(app: &mut App) {
    let (view, name) = {
        let confirm = app.resource::<Confirm>();
        let Some((_, name)) = &confirm.asked else {
            return;
        };
        (confirm.view, name.clone())
    };
    app.emit(
        Ask {
            title: format!("Kill {name}?"),
            message: "It stops at once, and anything it hasn't saved is lost.".into(),
        },
        view,
    );
}
