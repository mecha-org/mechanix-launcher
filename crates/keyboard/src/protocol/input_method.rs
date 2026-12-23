//! `zwp_input_method_v2` — the input-method-v2 protocol client.
//!
//! [`InputMethodState`] is a `Resource`; the module binds
//! `ZwpInputMethodManagerV2` conditionally from `Globals`, creates the
//! `ZwpInputMethodV2` object, and handles `ZwpInputMethodV2Event`.
//!
//! Inbound state is double-buffered: `activate`/`deactivate`/`content_type`
//! events fill a pending context applied on `done`. Surrounding text feeds the
//! typing context on `done`; change cause is not tracked. Outbound text
//! commits go through [`commit_text`].

use mecha_wayland::prelude::*;

use crate::complete::TextEdit;
use crate::predict::TypingContext;
use crate::visibility::KeyboardVisibilityExt;

/// The text-input context the compositor reports for the focused field.
///
/// Inbound state is double-buffered: events fill `pending`, `Done` copies it
/// into `current`. Fields mirror the protocol's "initial values".
#[derive(Debug, Clone)]
pub struct InputMethodContext {
    /// `true` once `activate` has applied (on a `done`); `false` after
    /// `deactivate` applies. Drives whether taps route through IM2.
    pub active: bool,
    /// The focused field's content purpose; picks the view shown on activate.
    pub purpose: ZwpTextInputV3ContentPurpose,
    /// The focused field's content hints (completion, spellcheck, ...).
    pub hint: ZwpTextInputV3ContentHint,
}

impl Default for InputMethodContext {
    fn default() -> Self {
        Self {
            active: false,
            purpose: ZwpTextInputV3ContentPurpose::Normal,
            hint: ZwpTextInputV3ContentHint::NONE,
        }
    }
}

/// All state the input-method-v2 client owns. Lives on the app as a `Resource`.
#[derive(Default)]
pub struct InputMethodState {
    /// The per-seat `zwp_input_method_v2` object; `None` until both the manager
    /// and a seat are available.
    pub input_method: Option<ZwpInputMethodV2>,

    /// The applied (post-`done`) inbound context — what the keyboard reads.
    pub current: InputMethodContext,
    /// The pending inbound context — what events are filling this batch.
    pending: InputMethodContext,
    /// Whether this batch carries an `activate`. A text input re-enabled
    /// while already active (a field tapped again) sends one, and that should
    /// bring back a keyboard the user hid.
    pending_activate: bool,
    /// Surrounding text and cursor received in this batch; cleared by
    /// `activate`, applied to the typing context on `done`.
    pending_surrounding: Option<(String, u32)>,

    /// Number of `done` events received. This is the serial echoed back in
    /// `commit(serial)`.
    pub serial: u32,

    /// `true` after `unavailable` — the object is inert.
    pub inert: bool,
}

impl Resource for InputMethodState {}

impl InputMethodState {
    /// Whether text taps should commit through IM2 rather than the
    /// virtual-keyboard-v1 transport. True only when active and not inert.
    pub fn should_commit(&self) -> bool {
        !self.inert && self.input_method.is_some() && self.current.active
    }
}

/// Commit `text` through `zwp_input_method_v2`: a `commit_string` followed by
/// `commit(serial)`. Returns `true` if sent (IM bound and active), `false` if
/// the caller should fall back to the virtual-keyboard transport.
pub(crate) fn commit_text(state: &InputMethodState, wl: &mut Wayland, text: &str) -> bool {
    if !state.should_commit() {
        return false;
    }
    let Some(im) = state.input_method else {
        return false;
    };
    let serial = state.serial;
    im.commit_string(&mut *wl, text);
    im.commit(&mut *wl, serial);
    true
}

/// Apply `edit` through `zwp_input_method_v2` as one atomic change: a
/// `delete_surrounding_text` (when it deletes anything), a `commit_string`
/// and `commit(serial)`, which the client applies together. Returns `true`
/// if sent (IM bound and active).
pub(crate) fn apply_edit(state: &InputMethodState, wl: &mut Wayland, edit: &TextEdit) -> bool {
    if !state.should_commit() {
        return false;
    }
    let Some(im) = state.input_method else {
        return false;
    };
    if edit.delete_before > 0 || edit.delete_after > 0 {
        im.delete_surrounding_text(&mut *wl, edit.delete_before, edit.delete_after);
    }
    if !edit.insert.is_empty() {
        im.commit_string(&mut *wl, &edit.insert);
    }
    im.commit(&mut *wl, state.serial);
    true
}

/// `Signal`: a text field gained focus, or changed purpose or hint while
/// focused. The keyboard picks the view to show from the purpose and hint.
#[derive(Debug, Clone, Copy)]
pub struct TextInputFocused {
    pub purpose: ZwpTextInputV3ContentPurpose,
    pub hint: ZwpTextInputV3ContentHint,
}
impl Signal for TextInputFocused {}

/// Module that binds the input-method manager global, creates the IM object,
/// and handles `ZwpInputMethodV2Event`. Install after `WaylandModule`.
pub struct InputMethodModule;

impl Module for InputMethodModule {
    fn install(self, app: &mut App) {
        app.insert_resource(InputMethodState::default());
        init(app);
        app.system(on_input_method_event);
    }
}

/// Try to bind the input-method manager and create the IM object.
fn init(app: &mut App) {
    if app.resource::<InputMethodState>().input_method.is_some()
        || app.resource::<InputMethodState>().inert
    {
        return;
    }

    let seat = *app.resource::<WlSeat>();

    // The manager is an optional global — not every compositor supports
    // input-method-v2. Bind it from `Globals` if advertised.
    let manager = app
        .resource::<Globals>()
        .find(ZwpInputMethodManagerV2::NAME)
        .cloned()
        .map(|g| {
            let (globals, mut wl) = app.query::<(Res<Globals>, ResMut<Wayland>)>();
            globals.bind::<ZwpInputMethodManagerV2>(&g, &mut wl)
        });

    let Some(manager) = manager else {
        tracing::warn!("compositor does not advertise zwp_input_method_manager_v2");
        return;
    };

    let im = {
        let mut wl = app.resource_mut::<Wayland>();
        manager.get_input_method(&mut wl, seat)
    };

    tracing::info!("input-method-v2 bound");
    app.resource_mut::<InputMethodState>().input_method = Some(im);
}

/// Handle the inbound double-buffered state machine: events fill `pending`,
/// `done` applies it to `current` and bumps the serial, `unavailable` marks the
/// object inert. An activate/deactivate also flips the keyboard surface
/// visibility through `KeyboardVisibilityExt`.
fn on_input_method_event(app: &mut App, event: &ZwpInputMethodV2Event) {
    // Both are computed inside the `InputMethodState` borrow and acted on
    // after the guard drops, since signalling needs `&mut App`.
    let mut focused: Option<TextInputFocused> = None;
    let mut surrounding: Option<(String, u32)> = None;
    let mut reset_context = false;
    let apply_visible: Option<bool> = {
        let st = &mut app.resource_mut::<InputMethodState>();
        if st.inert {
            return;
        }
        match event {
            ZwpInputMethodV2Event::Activate { .. } => {
                // Activate resets all prior inbound state then arms active.
                st.pending = InputMethodContext {
                    active: true,
                    ..Default::default()
                };
                st.pending_activate = true;
                st.pending_surrounding = None;
                tracing::info!("input-method: activate (pending)");
                None
            }
            ZwpInputMethodV2Event::Deactivate { .. } => {
                st.pending.active = false;
                tracing::info!("input-method: deactivate (pending)");
                None
            }
            ZwpInputMethodV2Event::SurroundingText { text, cursor, .. } => {
                st.pending_surrounding = Some((text.clone(), *cursor));
                None
            }
            ZwpInputMethodV2Event::TextChangeCause { .. } => None,
            ZwpInputMethodV2Event::ContentType { purpose, hint, .. } => {
                st.pending.purpose = *purpose;
                st.pending.hint = *hint;
                None
            }
            ZwpInputMethodV2Event::Done { .. } => {
                let next = st.pending.clone();
                let activated = std::mem::take(&mut st.pending_activate);
                surrounding = st.pending_surrounding.take();
                let prev = std::mem::replace(&mut st.current, next);
                let changed = prev.purpose != st.current.purpose || prev.hint != st.current.hint;
                // An activate while already active, for the same kind of
                // field, is the focused field tapped again: clients (GTK,
                // mecha-wayland's own fields) re-enable text input on every
                // tap in it. That is no new field; the surrounding text it
                // comes with says where the caret now is.
                let reactivated = activated && prev.active && !changed;
                let new_field = activated && !reactivated;
                // A new field (activate, or a purpose or hint change) or none
                // at all (deactivate): the word being tracked no longer
                // applies. Nor after a re-tap that did not say where the
                // caret went.
                reset_context = new_field
                    || (prev.active && !st.current.active)
                    || changed
                    || (reactivated && surrounding.is_none());
                st.serial = st.serial.wrapping_add(1);
                let now = &st.current;
                // Debug, not info: the client sends one per caret move,
                // dozens a second while gliding.
                tracing::debug!(
                    active = now.active,
                    serial = st.serial,
                    "input-method: state applied"
                );

                if now.active && (new_field || !prev.active || changed) {
                    focused = Some(TextInputFocused {
                        purpose: now.purpose,
                        hint: now.hint,
                    });
                }
                // Only an activate/deactivate moves the surface, so other
                // `done`s (e.g. surrounding-text updates) don't undo a manual
                // show or hide. An activate shows it even when already
                // active: the field was tapped again, maybe to bring back a
                // keyboard the user hid.
                if now.active && activated {
                    Some(true)
                } else {
                    (prev.active != now.active).then_some(now.active)
                }
            }
            ZwpInputMethodV2Event::Unavailable { .. } => {
                st.inert = true;
                tracing::warn!("input-method: unavailable; object now inert");
                None
            }
        }
    };
    if app.has_resource::<TypingContext>() {
        let mut ctx = app.resource_mut::<TypingContext>();
        if reset_context {
            ctx.reset();
        }
        if let Some((text, cursor)) = surrounding {
            ctx.set_surrounding(&text, cursor);
        }
    }
    if let Some(focused) = focused {
        app.signal(focused);
    }
    // A field shows the keyboard as the mode says: full, its bar alone, or
    // not at all (see `osk_mode`).
    match apply_visible {
        Some(true) => {
            let p = crate::osk_mode::field_presentation(app);
            app.present_keyboard(p);
        }
        Some(false) => app.set_keyboard_visibility(false),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visibility::KeyboardVisibility;

    fn app() -> App {
        let mut app = App::new();
        app.insert_resource(KeyboardVisibility::default());
        app.insert_resource(InputMethodState::default());
        app.insert_resource(TypingContext::default());
        app
    }

    fn surrounding(input_method: ZwpInputMethodV2) -> ZwpInputMethodV2Event {
        ZwpInputMethodV2Event::SurroundingText {
            input_method,
            text: "hi th".into(),
            cursor: 5,
            anchor: 5,
        }
    }
    fn content_type(input_method: ZwpInputMethodV2) -> ZwpInputMethodV2Event {
        ZwpInputMethodV2Event::ContentType {
            input_method,
            hint: ZwpTextInputV3ContentHint::from_bits_truncate(0x40),
            purpose: ZwpTextInputV3ContentPurpose::Email,
        }
    }

    fn send(app: &mut App, events: &[fn(ZwpInputMethodV2) -> ZwpInputMethodV2Event]) {
        let im = ZwpInputMethodV2(ObjectId(1));
        for e in events {
            on_input_method_event(app, &e(im));
        }
    }

    fn activate(input_method: ZwpInputMethodV2) -> ZwpInputMethodV2Event {
        ZwpInputMethodV2Event::Activate { input_method }
    }
    fn deactivate(input_method: ZwpInputMethodV2) -> ZwpInputMethodV2Event {
        ZwpInputMethodV2Event::Deactivate { input_method }
    }
    fn done(input_method: ZwpInputMethodV2) -> ZwpInputMethodV2Event {
        ZwpInputMethodV2Event::Done { input_method }
    }

    #[test]
    fn activate_shows_and_deactivate_hides() {
        let mut app = app();
        send(&mut app, &[activate, done]);
        assert!(app.keyboard_visible());
        send(&mut app, &[deactivate, done]);
        assert!(!app.keyboard_visible());
    }

    #[test]
    fn tapping_the_field_again_brings_back_a_hidden_keyboard() {
        let mut app = app();
        send(&mut app, &[activate, done]);
        app.set_keyboard_visibility(false);
        send(&mut app, &[activate, done]);
        assert!(app.keyboard_visible());
    }

    fn attached(app: &mut App, mode: crate::osk_mode::OskModeState) {
        app.insert_resource(mode);
    }

    #[test]
    fn with_a_physical_keyboard_a_field_gets_the_bar_alone() {
        use crate::osk_mode::{AttachedOsk, OskMode, OskModeState};
        use crate::visibility::KeyboardVisibility;
        let mut app = app();
        attached(
            &mut app,
            OskModeState {
                configured: OskMode::Auto,
                attached_osk: AttachedOsk::SuggestionsBar,
                attached: true,
                ..Default::default()
            },
        );
        send(&mut app, &[activate, done]);
        let v = *app.resource::<KeyboardVisibility>();
        assert!(v.visible && v.compact);
        assert!(!app.keyboard_shown(), "not until the bar shows");

        // Hidden instead, or the user flicked it away: nothing shows.
        for user in [None, Some(OskMode::ForceDisabled)] {
            let mut app = self::app();
            let hidden = if user.is_none() {
                AttachedOsk::Hidden
            } else {
                AttachedOsk::SuggestionsBar
            };
            attached(
                &mut app,
                OskModeState {
                    configured: OskMode::Auto,
                    attached_osk: hidden,
                    user,
                    attached: true,
                },
            );
            send(&mut app, &[activate, done]);
            assert!(!app.keyboard_visible());
        }
    }

    #[test]
    fn a_done_without_activate_keeps_a_manual_hide() {
        let mut app = app();
        send(&mut app, &[activate, done]);
        app.set_keyboard_visibility(false);
        send(&mut app, &[done]);
        assert!(!app.keyboard_visible());
    }

    #[test]
    fn surrounding_text_applies_on_done() {
        let mut app = app();
        send(&mut app, &[activate, surrounding, done]);
        assert_eq!(app.resource::<TypingContext>().prefix(), "th");
    }

    #[test]
    fn surrounding_before_done_is_not_applied() {
        let mut app = app();
        send(&mut app, &[surrounding]);
        assert_eq!(app.resource::<TypingContext>().prefix(), "");
    }

    fn other_surrounding(input_method: ZwpInputMethodV2) -> ZwpInputMethodV2Event {
        ZwpInputMethodV2Event::SurroundingText {
            input_method,
            text: "hi there".into(),
            cursor: 5,
            anchor: 5,
        }
    }

    #[test]
    fn a_retap_without_surrounding_text_drops_the_word() {
        let mut app = app();
        send(&mut app, &[activate, surrounding, done]);
        send(&mut app, &[activate, done]);
        assert_eq!(app.resource::<TypingContext>().prefix(), "");
    }

    #[test]
    fn a_retap_takes_the_word_under_the_new_caret() {
        let mut app = app();
        send(&mut app, &[activate, surrounding, done]);
        let local = app.resource::<TypingContext>().local_rev();
        send(&mut app, &[activate, other_surrounding, done]);
        let ctx = app.resource::<TypingContext>();
        assert_eq!((ctx.prefix().as_str(), ctx.word_after()), ("th", "ere"));
        // Not a reset of ours: an undo still checks the text itself.
        assert_eq!(ctx.local_rev(), local);
    }

    #[test]
    fn a_retap_is_not_a_newly_focused_field() {
        let mut app = app();
        app.insert_resource(Focused::default());
        app.system(record_focus);
        send(&mut app, &[activate, surrounding, done]);
        send(&mut app, &[activate, surrounding, done]);
        app.flush();
        assert_eq!(app.resource::<Focused>().0.len(), 1);
        // A different kind of field is.
        send(&mut app, &[activate, content_type, done]);
        app.flush();
        assert_eq!(app.resource::<Focused>().0.len(), 2);
    }

    #[test]
    fn deactivate_resets_context() {
        let mut app = app();
        send(&mut app, &[activate, surrounding, done]);
        send(&mut app, &[deactivate, done]);
        assert_eq!(app.resource::<TypingContext>().prefix(), "");
    }

    #[test]
    fn purpose_change_resets_context() {
        let mut app = app();
        send(&mut app, &[activate, surrounding, done]);
        assert_eq!(app.resource::<TypingContext>().prefix(), "th");
        send(&mut app, &[content_type, done]);
        assert_eq!(app.resource::<TypingContext>().prefix(), "");
    }

    #[test]
    fn content_type_stores_hint() {
        let mut app = app();
        send(&mut app, &[activate, content_type, done]);
        let cur = &app.resource::<InputMethodState>().current;
        assert_eq!(
            cur.hint,
            ZwpTextInputV3ContentHint::from_bits_truncate(0x40)
        );
        assert_eq!(cur.purpose, ZwpTextInputV3ContentPurpose::Email);
    }

    /// Every `TextInputFocused` signalled, in order.
    #[derive(Default)]
    struct Focused(Vec<ZwpTextInputV3ContentHint>);
    impl Resource for Focused {}

    fn record_focus(app: &mut App, f: &TextInputFocused) {
        app.resource_mut::<Focused>().0.push(f.hint);
    }

    /// Same purpose as the default field, `hidden_text` toggled on.
    fn hidden_text(input_method: ZwpInputMethodV2) -> ZwpInputMethodV2Event {
        ZwpInputMethodV2Event::ContentType {
            input_method,
            hint: ZwpTextInputV3ContentHint::HIDDENTEXT,
            purpose: InputMethodContext::default().purpose,
        }
    }

    #[test]
    fn hint_only_change_refocuses_and_drops_the_word() {
        let mut app = app();
        app.insert_resource(Focused::default());
        app.system(record_focus);
        send(&mut app, &[activate, surrounding, done]);
        app.flush();
        assert_eq!(app.resource::<Focused>().0.len(), 1);
        assert_eq!(app.resource::<TypingContext>().prefix(), "th");

        // The field toggles hidden_text, purpose unchanged.
        send(&mut app, &[hidden_text, done]);
        app.flush();
        assert_eq!(
            app.resource::<Focused>().0,
            vec![
                ZwpTextInputV3ContentHint::NONE,
                ZwpTextInputV3ContentHint::HIDDENTEXT
            ],
            "the field is re-evaluated with its new hint"
        );
        assert_eq!(
            app.resource::<TypingContext>().prefix(),
            "",
            "the word straddling the toggle is dropped"
        );

        // A done with nothing changed does not refocus.
        send(&mut app, &[done]);
        app.flush();
        assert_eq!(app.resource::<Focused>().0.len(), 2);
    }
}
