//! The keys by gamepad, as the host sees it: whether they have the pad now
//! ([`keys_take_pad`]), and what it asks of them ([`KeysIntent`]).
//!
//! The keyboard knows no pad, button or repeat: the host reads the pad and
//! says what is meant. `touch::pad` does it.

use mecha_wayland::prelude::*;

use crate::visibility::{KeyboardVisibilityExt, are_keys_visible};
use crate::widget::keyboard::Keyboard;

/// What a gamepad asks of the keys. Dropped while they are hidden, but for
/// a key let go of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeysIntent {
    /// Move the highlight, or in what a held key opened. Hidden, it is only
    /// shown.
    Move(NavDirection),
    /// Press or let go of a key, as a finger does: held, it repeats, opens
    /// its accents or locks Shift.
    Key {
        key: PadKey,
        pressed: bool,
    },
    CaretLeft,
    CaretRight,
    /// Close what a held key opened, else the emoji search, else hide the
    /// keys and leave the text field, if it is one of the host's.
    Back,
}
impl Signal for KeysIntent {}

/// The key a button presses. One the view doesn't have does nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadKey {
    /// The highlighted one, or what is highlighted on the bar over them.
    Highlighted,
    Backspace,
    Space,
    Shift,
    Enter,
}

/// The gamepad was the last thing used: the highlight then shows as soon as
/// the keys do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PadInUse(pub(crate) bool);
impl Resource for PadInUse {}

/// A [`KeysIntent`], at the keyboard widget.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OnKeys(pub(crate) KeysIntent);
impl Event for OnKeys {}

/// The highlight goes, a finger having come.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HideHighlight;
impl Event for HideHighlight {}

/// The keys were laid out: the highlight follows its key.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FollowLayout;
impl Event for FollowLayout {}

/// Whether the keys have the gamepad: they show, and there is something to
/// type into. That is any app, or a text field of the host's own being
/// edited in the window with the keyboard.
pub fn keys_take_pad(app: &App) -> bool {
    if !are_keys_visible(app) {
        return false;
    }
    let Some(window) = host_window(app) else {
        return true;
    };
    let field = app.resource::<KeyboardFocus>().focused();
    field.is_some_and(|id| {
        app.widget::<Input>(id).is_some()
            && app.component::<InWindow>(id).and_then(|w| w.0) == Some(window)
    })
}

/// The host's window with the keyboard, if one has it.
fn host_window(app: &App) -> Option<NodeId> {
    app.has_resource::<KeyboardWindow>()
        .then(|| app.resource::<KeyboardWindow>().0)
        .flatten()
}

/// The gamepad was used, for anything. Call it before what the use does.
pub fn note_pad_use(app: &mut App) {
    set_in_use(app, true);
}

fn set_in_use(app: &mut App, now: bool) {
    if app.has_resource::<PadInUse>() && app.resource::<PadInUse>().0 != now {
        app.resource_mut::<PadInUse>().0 = now;
    }
}

pub(crate) fn install(app: &mut App) {
    app.insert_resource(PadInUse::default());
    app.system(on_intent).system(on_press).system(on_layout);
}

fn keyboard(app: &mut App) -> Option<NodeId> {
    app.widgets::<Keyboard>().map(|(id, _)| id).next()
}

fn on_intent(app: &mut App, intent: &KeysIntent) {
    let lets_go = matches!(intent, KeysIntent::Key { pressed: false, .. });
    if !(lets_go || are_keys_visible(app)) {
        return;
    }
    if let Some(kb) = keyboard(app) {
        app.emit(OnKeys(*intent), kb);
    }
}

/// A touch anywhere, as it hides the shell's focus ring.
fn on_press(app: &mut App, _: &Emitted<Press>) {
    set_in_use(app, false);
    if app.keyboard_shown()
        && let Some(kb) = keyboard(app)
    {
        app.emit(HideHighlight, kb);
    }
}

fn on_layout(app: &mut App, e: &LayoutDone) {
    if e.recomputed()
        && app.keyboard_shown()
        && let Some(kb) = keyboard(app)
    {
        app.emit(FollowLayout, kb);
    }
}
