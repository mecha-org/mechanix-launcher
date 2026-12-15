//! Routes a tapped key's [`KeyAction`]: view switches and modifier latches go
//! to the view/latch controllers; every other action is a keystroke emitted
//! through the input method (preferred) or the virtual keyboard (fallback),
//! consuming any latched modifier. Control keys ([`repeats`]) are held down
//! for as long as the finger is, so the client's key repeat runs, as are the
//! pointing stick's arrows ([`hold_direction`], Shift+arrow in select mode);
//! a glide taps arrows instead ([`tap_direction`]).
//! Using any key but the pointing stick ends its select mode. Each
//! keystroke also updates the [`TypingContext`], handing finished words to the
//! active profile's recorder.

use mecha_wayland::prelude::*;
use xkbcommon::xkb::Keysym;

use crate::complete::{Completion, Kind, TextEdit};
use crate::emoji_search;
use crate::field::Field;
use crate::layout::emoji::Emoji;
use crate::layout::{KeyAction, Modifier, Page};
use crate::modifiers::latch::{LatchedState, consume_latch, toggle_latch};
use crate::modifiers::pointing_stick::{self, PointingStickMode};
use crate::modifiers::shift::{self, Shift, ShiftState};
use crate::predict::{Prediction, TypingContext};
use crate::protocol::input_method::{self, InputMethodState};
use crate::protocol::virtual_keyboard::{self, VirtualKeyboardState};
use crate::touch::pointing_stick::Direction;
use crate::view::{switch_view, view_for};
use crate::widget::keyboard::Keyboard;

/// Route a tapped key's action. View switches and modifier latches mutate the
/// Keyboard widget state; every other action is a keystroke the virtual
/// keyboard emits (consuming any latched modifier).
pub(crate) fn dispatch(ctx: &mut Context<'_, Keyboard>, action: &KeyAction, time: u32) {
    // Using any other key ends the pointing stick's select mode.
    if !matches!(action, KeyAction::PointingStick) {
        pointing_stick::reset(ctx);
    }
    if emoji_search::active(ctx) && search_key(ctx, action) {
        return;
    }
    match action {
        KeyAction::SetView(name) => {
            switch_view(ctx, name);
        }
        KeyAction::LatchModifier(m) => {
            toggle_latch(ctx, *m);
        }
        KeyAction::EmitKeysym(ks) => {
            let (ks, letter) = shifted_keysym(*ks, ctx.resource::<Shift>().state());
            let ks = &ks;
            let latched_mask = latched_mask(ctx);
            // Printable keysyms commit via IM2; control keysyms fall back to
            // the virtual-keyboard-v1 keysym transport. A latched modifier
            // forces the keycode path — IM2 commits plain text and would drop
            // the modifier.
            let text = virtual_keyboard::keysym_text(*ks);
            let typed = commits_as_text(latched_mask, text.as_deref())
                && text.as_deref().is_some_and(|text| type_text(ctx, text));
            if !typed {
                vk_emit_keysym(ctx, *ks, latched_mask);
            }
            consume_latch(ctx);
            if letter {
                shift::typed_letter(ctx);
            }
            match text {
                // `type_text` noted it.
                _ if typed => {}
                Some(text) if latched_mask == 0 => note_text(ctx, &text),
                Some(_) => ctx.resource_mut::<TypingContext>().clear(),
                None => note_control(ctx, *ks),
            }
        }
        KeyAction::EmitText(text) => {
            let (text, letter) = shifted_text(text, ctx.resource::<Shift>().state());
            let text = &text;
            let latched_mask = latched_mask(ctx);
            let typed = commits_as_text(latched_mask, Some(text)) && type_text(ctx, text);
            if !typed {
                for ks in text_keysyms(text) {
                    vk_emit_keysym(ctx, ks, latched_mask);
                }
            }
            consume_latch(ctx);
            if letter {
                shift::typed_letter(ctx);
            }
            if typed {
                // `type_text` noted it.
            } else if latched_mask == 0 {
                note_text(ctx, text);
            } else {
                ctx.resource_mut::<TypingContext>().clear();
            }
        }
        KeyAction::Page(page) => {
            let me = ctx.me();
            match view_for(&me.views, me.family, *page) {
                Some(idx) => {
                    let name = me.views[idx].name.clone();
                    switch_view(ctx, &name);
                }
                None => tracing::warn!(?page, "no view for page; ignored"),
            }
        }
        KeyAction::Family(family) => {
            let me = ctx.me();
            match view_for(&me.views, *family, Page::Letters) {
                Some(idx) => {
                    me.family = *family;
                    let name = me.views[idx].name.clone();
                    switch_view(ctx, &name);
                }
                None => tracing::warn!(?family, "no view for family; ignored"),
            }
        }
        KeyAction::Shift => shift::released(ctx, time),
        KeyAction::PointingStick => pointing_stick::toggle(ctx),
        KeyAction::Unhandled(name) => {
            tracing::info!(action = %name, "tapped key with no wired action");
        }
    }
}

/// While an emoji search is typed, act on a tapped key's `action` there if
/// it is one the search takes; returns whether it was. Printable keys type
/// into the query, cased as usual (a letter spends a one-shot shift); the
/// emoji key goes back to the emoji page; the pointing stick does nothing.
/// Page and view switches, Shift and the latches work as ever.
fn search_key(ctx: &mut Context<'_, Keyboard>, action: &KeyAction) -> bool {
    let state = ctx.resource::<Shift>().state();
    let (text, letter) = match action {
        KeyAction::EmitKeysym(ks) => {
            let (ks, letter) = shifted_keysym(*ks, state);
            (virtual_keyboard::keysym_text(ks), letter)
        }
        KeyAction::EmitText(text) => {
            let (text, letter) = shifted_text(text, state);
            (Some(text), letter)
        }
        KeyAction::Page(Page::Emoji) => {
            emoji_search::exit(ctx);
            return true;
        }
        KeyAction::PointingStick => return true,
        _ => return false,
    };
    if let Some(text) = text {
        emoji_search::type_text(ctx, &text);
    }
    if letter {
        shift::typed_letter(ctx);
    }
    true
}

/// Type long-press choice `choice` of a key; `key_letter` is the key's own
/// letter, if it has one. A single character goes the way a key's keysym
/// does (latched modifiers apply; uppercased under shift), a longer choice
/// the way a key's text does. A choice from a letter key spends a one-shot
/// shift, whatever it types.
pub(crate) fn dispatch_choice(
    ctx: &mut Context<'_, Keyboard>,
    choice: &str,
    key_letter: Option<char>,
    time: u32,
) {
    let action = choice_action(choice, ctx.resource::<Shift>().state());
    dispatch(ctx, &action, time);
    if spends_shift(key_letter) {
        shift::typed_letter(ctx);
    }
}

/// The action that types long-press `choice` under shift `state`.
fn choice_action(choice: &str, state: ShiftState) -> KeyAction {
    let cased = shift::cased_choice(choice, state);
    let mut chars = cased.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => KeyAction::EmitKeysym(Keysym::from_char(c)),
        _ => KeyAction::EmitText(cased),
    }
}

/// Whether typing a choice of a key with letter `key_letter` spends a
/// one-shot shift.
fn spends_shift(key_letter: Option<char>) -> bool {
    key_letter.is_some()
}

/// Whether a keystroke with `text` (if printable) goes to the input method as
/// text: only with no modifier latched, which IM text would drop.
fn commits_as_text(latched_mask: u32, text: Option<&str>) -> bool {
    latched_mask == 0 && text.is_some()
}

/// The keysyms that type `text` one character at a time.
fn text_keysyms(text: &str) -> Vec<Keysym> {
    text.chars().map(Keysym::from_char).collect()
}

/// The keysym a tapped key types under shift `state`, and whether it is a
/// letter (so it spends a one-shot shift, capital keys included). Only `a`-`z`
/// are uppercased; digits and symbols stay.
fn shifted_keysym(ks: Keysym, state: ShiftState) -> (Keysym, bool) {
    match virtual_keyboard::keysym_text(ks).as_deref() {
        Some(t) if t.len() == 1 => {
            let (c, letter) = shift::shift_char(t.chars().next().unwrap(), state);
            if letter {
                (Keysym::from_char(c), true)
            } else {
                (ks, false)
            }
        }
        _ => (ks, false),
    }
}

/// [`shifted_keysym`] for single-character text.
fn shifted_text(text: &str, state: ShiftState) -> (String, bool) {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => {
            let (c, letter) = shift::shift_char(c, state);
            if letter {
                (c.to_string(), true)
            } else {
                (text.to_string(), false)
            }
        }
        _ => (text.to_string(), false),
    }
}

/// Whether a key with this action is held down while pressed (so the focused
/// client repeats it) rather than tapped on click: non-printable keysyms such
/// as BackSpace, Delete and the arrows. Printable keys stay tap-only.
pub(crate) fn repeats(action: &KeyAction) -> bool {
    matches!(action, KeyAction::EmitKeysym(ks) if virtual_keyboard::keysym_text(*ks).is_none())
}

/// Press a [`repeats`] key's keysym through the virtual keyboard and leave it
/// down until [`release`], consuming any latched modifier. The latch is
/// cleared now but its mask stays applied until the key is released. Like
/// any other key used, it ends the pointing stick's select mode. A
/// BackSpace right after a suggestion was accepted undoes that instead and
/// presses nothing. Returns whether the key was pressed.
pub(crate) fn hold(ctx: &mut Context<'_, Keyboard>, ks: Keysym) -> bool {
    pointing_stick::reset(ctx);
    // While an emoji search is typed, BackSpace edits its query and Return
    // types the best result; other keys do nothing. None of them repeat.
    if emoji_search::active(ctx) {
        match ks {
            Keysym::BackSpace => emoji_search::backspace(ctx),
            Keysym::Return | Keysym::KP_Enter => emoji_search::pick(ctx, 0),
            _ => {}
        }
        return false;
    }
    if ks == Keysym::BackSpace && undo_suggestion(ctx) {
        return false;
    }
    press_and_hold(ctx, ks, 0);
    true
}

/// Press the arrow `ks` for the pointing stick's held direction and leave it
/// down until [`release`], as [`hold`] does, with Shift held too in select
/// mode. The mode is kept.
pub(crate) fn hold_direction(ctx: &mut Context<'_, Keyboard>, ks: Keysym) {
    // Its key does nothing while an emoji search is typed; this is a guard.
    if emoji_search::active(ctx) {
        return;
    }
    let shift = if ctx.resource::<PointingStickMode>().select() {
        ctx.resource::<VirtualKeyboardState>().shift_mask
    } else {
        0
    };
    press_and_hold(ctx, ks, shift);
}

/// Tap the arrow for `d` `count` times, as a glide's caret steps: with
/// Shift in the pointing stick's select mode, which is kept, and without
/// latched modifiers (left for the next key). The caret may have moved
/// (see [`TypingContext::caret_key`]).
pub(crate) fn tap_direction(ctx: &mut Context<'_, Keyboard>, d: Direction, count: u32) {
    // While an emoji search is typed, a glide moves the query's caret.
    if emoji_search::active(ctx) {
        match d.keysym() {
            Keysym::Left => emoji_search::step(ctx, true, count),
            Keysym::Right => emoji_search::step(ctx, false, count),
            _ => {}
        }
        return;
    }
    let shift = if ctx.resource::<PointingStickMode>().select() {
        ctx.resource::<VirtualKeyboardState>().shift_mask
    } else {
        0
    };
    {
        let (mut vk, mut wl) = ctx.fetch::<(ResMut<VirtualKeyboardState>, ResMut<Wayland>)>();
        for _ in 0..count {
            virtual_keyboard::emit_keysym(&mut vk, &mut wl, d.keysym(), shift);
        }
    }
    note_control(ctx, d.keysym());
}

/// Press `ks` with `extra_mask` and any latched modifiers, leaving it down,
/// then spend the latch and note the keystroke.
fn press_and_hold(ctx: &mut Context<'_, Keyboard>, ks: Keysym, extra_mask: u32) {
    let latched_mask = latched_mask(ctx) | extra_mask;
    {
        let (mut vk, mut wl) = ctx.fetch::<(ResMut<VirtualKeyboardState>, ResMut<Wayland>)>();
        virtual_keyboard::press_keysym(&mut vk, &mut wl, ks, latched_mask);
    }
    consume_latch(ctx);
    note_control(ctx, ks);
}

/// Release the key [`hold`] pressed, if any.
pub(crate) fn release(ctx: &mut Context<'_, Keyboard>) {
    let (mut vk, mut wl) = ctx.fetch::<(ResMut<VirtualKeyboardState>, ResMut<Wayland>)>();
    virtual_keyboard::release_held(&mut vk, &mut wl);
}

/// Accept suggestion `index` of the bar: replace the word around the cursor
/// with it in one input-method commit. The bar only shows while the input
/// method is active, so there is no virtual-keyboard fallback; if it went
/// inactive meanwhile, nothing is typed. Like any key, it ends the pointing
/// stick's select mode and spends a one-shot shift.
pub(crate) fn accept_suggestion(ctx: &mut Context<'_, Keyboard>, index: usize) {
    accept(ctx, index, None);
}

/// [`accept_suggestion`] for emoji suggestion `index`, typing `emoji` (a
/// skin tone form of it picked from its row) instead of its own.
pub(crate) fn accept_emoji_suggestion(ctx: &mut Context<'_, Keyboard>, index: usize, emoji: &str) {
    accept(ctx, index, Some(emoji));
}

/// Accept suggestion `index`; an emoji one types `emoji` if given, else
/// itself in the skin tone picked.
fn accept(ctx: &mut Context<'_, Keyboard>, index: usize, emoji: Option<&str>) {
    pointing_stick::reset(ctx);
    // While the caret settles the bar shows the last word's suggestions,
    // whose edits no longer fit: a tap then does nothing.
    let Some(mut suggestion) = ctx.resource::<Completion>().get(index).cloned() else {
        return;
    };
    // An emoji goes in as the bar shows it: in the skin tone picked.
    if suggestion.kind == Kind::Emoji {
        let typed = match emoji {
            Some(e) => e.to_owned(),
            None => ctx.resource_mut::<Emoji>().toned(&suggestion.edit.insert),
        };
        suggestion.edit.insert = typed.clone();
        suggestion.label = typed;
    }
    if !replace_word(ctx, &suggestion.edit, "") {
        tracing::warn!("suggestion tapped with no active input method; ignored");
        return;
    }
    // No haptic here: the touch gave one when it landed on the suggestion,
    // as a key's press does.
    tracing::info!(word = %suggestion.label, kind = ?suggestion.kind, "accepted suggestion");
    shift::typed_letter(ctx);
}

/// Type `emoji` (an emoji search result) through the input method as it
/// is: no autocorrection, no virtual-keyboard fallback (the search only
/// shows with the input method active). Like any key, it ends the pointing
/// stick's select mode.
pub(crate) fn commit_emoji(ctx: &mut Context<'_, Keyboard>, emoji: &str) {
    pointing_stick::reset(ctx);
    if !im_commit_text(ctx, emoji) {
        tracing::warn!("emoji picked with no active input method; ignored");
        return;
    }
    tracing::info!(input = %emoji, "emoji search");
    note_text(ctx, emoji);
}

/// Type printable `text` through the input method (no modifier latched)
/// and note it in the typing context. If `text` ends a word that is almost
/// certainly misspelled ([`Completion::autocorrection`]), the same commit
/// replaces that word with its correction, which a backspace right after
/// takes back. Returns `false`, having typed and noted nothing, when the
/// input method is not active.
fn type_text(ctx: &mut Context<'_, Keyboard>, text: &str) -> bool {
    let fix = {
        let (mut completion, typing, st) = ctx.fetch::<(
            ResMut<Completion>,
            Res<TypingContext>,
            Res<InputMethodState>,
        )>();
        completion.autocorrection(&typing, &st, text)
    };
    match fix {
        Some(fix) if replace_word(ctx, &fix, text) => {
            tracing::info!(input = %fix.insert, "autocorrected");
        }
        // Not sent: the input method is inactive, and a plain commit would
        // fail too.
        Some(_) => return false,
        None => {
            if !im_commit_text(ctx, text) {
                return false;
            }
            tracing::info!(input = %text, "input method");
            note_text(ctx, text);
        }
    }
    true
}

/// Apply `edit`, which replaces the word around the cursor and the
/// `typed_after` it is typed with, in one input-method commit; note it,
/// recording the words it finished, and remember how a backspace right
/// after undoes it. Returns `false`, having changed nothing, when the input
/// method is not active.
fn replace_word(ctx: &mut Context<'_, Keyboard>, edit: &TextEdit, typed_after: &str) -> bool {
    let sent = {
        let (st, mut wl) = ctx.fetch::<(Res<InputMethodState>, ResMut<Wayland>)>();
        input_method::apply_edit(&st, &mut wl, edit)
    };
    if !sent {
        return false;
    }
    let (words, word, rev) = {
        let mut typing = ctx.resource_mut::<TypingContext>();
        // What the edit deleted before the cursor: the word's prefix, or
        // more (an emoji's `:name`).
        let deleted = typing.text_before(edit.delete_before);
        let word = format!("{deleted}{}", typing.word_after());
        let words = typing.replaced_before(&deleted, &edit.insert);
        (words, word, typing.local_rev())
    };
    ctx.resource_mut::<Completion>()
        .remember_undo(word, typed_after, edit.insert.clone(), rev);
    record(ctx, words);
    true
}

/// Take back the last accepted suggestion or autocorrection, if a backspace
/// now may (see [`Completion::take_undo`]): its text is replaced by the word
/// as it was typed (and the separator typed with an autocorrection), the
/// caret after it. Returns whether it did.
fn undo_suggestion(ctx: &mut Context<'_, Keyboard>) -> bool {
    let Some(undo) = ({
        let (mut completion, typing) = ctx.fetch::<(ResMut<Completion>, Res<TypingContext>)>();
        completion.take_undo(&typing, std::time::Instant::now())
    }) else {
        return false;
    };
    let sent = {
        let (st, mut wl) = ctx.fetch::<(Res<InputMethodState>, ResMut<Wayland>)>();
        input_method::apply_edit(&st, &mut wl, &undo.edit())
    };
    if !sent {
        return false;
    }
    tracing::info!(word = %undo.word, "undid suggestion");
    ctx.resource_mut::<TypingContext>()
        .replaced_before(&undo.inserted, &undo.original);
    true
}

/// Finish the word being typed, handing it to the recorder.
pub(crate) fn end_word(ctx: &mut Context<'_, Keyboard>) {
    let word = ctx.resource_mut::<TypingContext>().end_word();
    record(ctx, word);
}

/// Text was committed: extend the word, recording any it finished.
fn note_text(ctx: &mut Context<'_, Keyboard>, text: &str) {
    let words = ctx.resource_mut::<TypingContext>().committed(text);
    record(ctx, words);
}

/// A non-printable keysym was sent (tapped, or the start of a hold): BackSpace
/// deletes one character, Return and Tab finish the word, anything else (an
/// arrow, Delete, Home, ...) may move the cursor (see
/// [`TypingContext::caret_key`]).
fn note_control(ctx: &mut Context<'_, Keyboard>, ks: Keysym) {
    match ks {
        Keysym::BackSpace => ctx.resource_mut::<TypingContext>().backspace(),
        Keysym::Return | Keysym::Tab => end_word(ctx),
        _ => ctx.resource_mut::<TypingContext>().caret_key(),
    }
}

/// Hand finished words to the recorder and the completion source, if the
/// focused field's profile allows.
fn record(ctx: &mut Context<'_, Keyboard>, words: impl IntoIterator<Item = String>) {
    let field = Field::current(ctx);
    let (mut prediction, mut completion) = ctx.fetch::<(ResMut<Prediction>, ResMut<Completion>)>();
    if !prediction.active(field).0.may_record {
        return;
    }
    for word in words {
        prediction.recorder.record(&word);
        completion.learn(&word);
    }
}

/// The combined modifier mask of every currently-latched modifier, to OR into
/// a keystroke. Reads from the [`LatchedState`] resource.
fn latched_mask(ctx: &Context<'_, Keyboard>) -> u32 {
    let latched = ctx.resource::<LatchedState>();
    let masks = &ctx.resource::<VirtualKeyboardState>().mod_masks;
    Modifier::ALL
        .into_iter()
        .filter(|&m| latched.get(m))
        .filter_map(|m| masks.get(&m).copied())
        .fold(0, |acc, mask| acc | mask)
}

/// Commit `text` through the input method when it's bound and active.
fn im_commit_text(ctx: &mut Context<'_, Keyboard>, text: &str) -> bool {
    let (st, mut wl) = ctx.fetch::<(Res<InputMethodState>, ResMut<Wayland>)>();
    input_method::commit_text(&st, &mut wl, text)
}

/// Send one keysym as a keycode down+up through the virtual keyboard.
fn vk_emit_keysym(ctx: &mut Context<'_, Keyboard>, ks: Keysym, latched_mask: u32) {
    let (mut vk, mut wl) = ctx.fetch::<(ResMut<VirtualKeyboardState>, ResMut<Wayland>)>();
    virtual_keyboard::emit_keysym(&mut vk, &mut wl, ks, latched_mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keysym_of(action: KeyAction) -> Option<Keysym> {
        match action {
            KeyAction::EmitKeysym(ks) => Some(ks),
            _ => None,
        }
    }

    /// A Control modifier mask.
    const CTRL: u32 = 4;

    const ALL: [ShiftState; 3] = [ShiftState::Off, ShiftState::OneShot, ShiftState::Locked];

    #[test]
    fn letters_are_uppercased_when_shifted() {
        let q = Keysym::from_char('q');
        assert_eq!(shifted_keysym(q, ShiftState::Off), (q, true));
        for s in [ShiftState::OneShot, ShiftState::Locked] {
            assert_eq!(shifted_keysym(q, s), (Keysym::from_char('Q'), true));
            assert_eq!(shifted_text("q", s), ("Q".to_string(), true));
        }
        assert_eq!(shifted_text("q", ShiftState::Off), ("q".to_string(), true));
    }

    #[test]
    fn digits_and_symbols_are_unchanged() {
        for s in ALL {
            for c in ['1', ',', '$'] {
                let ks = Keysym::from_char(c);
                assert_eq!(shifted_keysym(ks, s), (ks, false));
                assert_eq!(shifted_text(&c.to_string(), s), (c.to_string(), false));
            }
            assert_eq!(shifted_text("ab", s), ("ab".to_string(), false));
            assert_eq!(
                shifted_keysym(Keysym::BackSpace, s),
                (Keysym::BackSpace, false)
            );
        }
    }

    #[test]
    fn capital_keys_stay_capital_but_still_count_as_letters() {
        let q = Keysym::from_char('Q');
        assert_eq!(shifted_keysym(q, ShiftState::Off), (q, true));
        assert_eq!(
            shifted_text("Q", ShiftState::OneShot),
            ("Q".to_string(), true)
        );
    }

    #[test]
    fn shifted_choice_is_uppercase_and_shift_resets() {
        let mut s = Shift::default();
        s.tap(0);
        assert_eq!(
            keysym_of(choice_action("é", s.state())),
            Some(Keysym::from_char('É'))
        );
        assert_eq!(
            keysym_of(choice_action("é", ShiftState::Off)),
            Some(Keysym::from_char('é'))
        );
        // Non-letters and capitals without a one-character form stay.
        assert_eq!(
            keysym_of(choice_action("3", ShiftState::Locked)),
            Some(Keysym::from_char('3'))
        );
        assert_eq!(
            keysym_of(choice_action("ß", ShiftState::Locked)),
            Some(Keysym::from_char('ß'))
        );
        // A choice from a letter key spends the one-shot shift, even a digit.
        assert!(spends_shift(Some('e')));
        assert!(!spends_shift(None));
        assert_eq!(s.typed_letter(), ShiftState::Off);
    }

    #[test]
    fn latched_ctrl_applies_to_single_char_choice() {
        // A single-character choice takes the keysym path, which a latched
        // modifier sends as a keycode with the mask rather than as IM text.
        let ks = keysym_of(choice_action("1", ShiftState::Off)).unwrap();
        assert_eq!(ks, Keysym::from_char('1'));
        let text = virtual_keyboard::keysym_text(ks);
        assert!(!commits_as_text(CTRL, text.as_deref()));
        assert!(commits_as_text(0, text.as_deref()));
    }

    #[test]
    fn multi_char_choice_with_latch_types_char_by_char() {
        let action = choice_action(".org", ShiftState::OneShot);
        assert!(matches!(action, KeyAction::EmitText(t) if t == ".org"));
        assert!(!commits_as_text(CTRL, Some(".org")));
        assert_eq!(
            text_keysyms(".org"),
            ['.', 'o', 'r', 'g'].map(Keysym::from_char).to_vec()
        );
    }

    #[test]
    fn typed_letter_spends_one_shot_only() {
        let mut s = Shift::default();
        s.tap(0);
        let (_, letter) = shifted_keysym(Keysym::from_char('q'), s.state());
        assert!(letter);
        assert_eq!(s.typed_letter(), ShiftState::Off);
        s.tap(1000);
        s.tap(1100);
        assert_eq!(s.typed_letter(), ShiftState::Locked);
    }
}
