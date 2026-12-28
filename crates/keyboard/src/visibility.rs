//! The keyboard surface's shown/hidden state.
//!
//! Driven by input-method `activate`/`deactivate` (applied at `done`), shown
//! by the host with [`show_keyboard`] and hidden by a downward flick on the
//! keys; all write through [`KeyboardVisibilityExt`]. A
//! [`KeyboardVisibilityChanged`] signal is fanned out as an
//! [`ApplyKeyboardVisibility`] event by a system, which the keyboard surface
//! widget (map/unmap) and the keyboard widget (cancel touch, drop Shift on
//! hide, the keys or the bar only) subscribe to.
//!
//! A visible keyboard is either full (the keys) or compact (the suggestion
//! bar only, with a physical keyboard attached; see [`crate::osk_mode`]). A
//! compact one shows only while its bar does: [`KeyboardVisibility::shown`].

use mecha_wayland::prelude::*;

use crate::osk_mode::{OskModeState, Presentation};

/// The keyboard surface's shown/hidden state.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyboardVisibility {
    /// Wanted: a field asked for it, or the user did.
    pub visible: bool,
    /// The suggestion bar only, without the keys.
    pub compact: bool,
    /// The suggestion bar shows, as the keyboard widget keeps it.
    pub bar: bool,
}
impl Resource for KeyboardVisibility {}

impl KeyboardVisibility {
    /// Whether anything of the keyboard shows: a full keyboard while
    /// visible, a compact one while its bar shows too.
    pub fn shown(&self) -> bool {
        self.visible && (!self.compact || self.bar)
    }
}

/// `Signal`: the visibility flag changed — fan out [`ApplyKeyboardVisibility`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyboardVisibilityChanged;
impl Signal for KeyboardVisibilityChanged {}

/// `Event`: re-apply the current visibility to the surface. Broadcast to the
/// root and every descendant; the keyboard surface widget handles it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ApplyKeyboardVisibility;
impl Event for ApplyKeyboardVisibility {}

/// Set `visible`/`compact`, returning whether anything changed. A hide
/// keeps `compact`, which the next show sets.
fn present(v: &mut KeyboardVisibility, p: Option<Presentation>) -> bool {
    let (visible, compact) = match p {
        Some(p) => (true, p == Presentation::Compact),
        None => (false, v.compact),
    };
    if (v.visible, v.compact) == (visible, compact) {
        return false;
    }
    v.visible = visible;
    v.compact = compact;
    true
}

/// Record whether the bar shows, returning whether that changes what shows.
fn set_bar(v: &mut KeyboardVisibility, bar: bool) -> bool {
    if v.bar == bar {
        return false;
    }
    let before = v.shown();
    v.bar = bar;
    before != v.shown()
}

/// The single visibility setter: the input-method `done` handler,
/// [`show_keyboard`] and the closing flick all go through here. Implemented for `App` (systems) and `Context`
/// (widget handlers) so the same call works at every site.
pub trait KeyboardVisibilityExt {
    /// The current visibility flag: wanted, if maybe compact with no bar.
    fn keyboard_visible(&self) -> bool;
    /// Whether anything of the keyboard shows ([`KeyboardVisibility::shown`]).
    fn keyboard_shown(&self) -> bool;
    /// Show it full or hide it, and signal the change (no-op if already so).
    fn set_keyboard_visibility(&mut self, visible: bool) {
        self.present_keyboard(visible.then_some(Presentation::Full));
    }
    /// Show it as `p`, or hide it for `None`, and signal the change.
    fn present_keyboard(&mut self, p: Option<Presentation>);
    /// Record whether the suggestion bar shows; signals if that shows or
    /// hides a compact keyboard.
    fn set_suggestion_bar(&mut self, shown: bool);
}

impl KeyboardVisibilityExt for App {
    fn keyboard_visible(&self) -> bool {
        self.resource::<KeyboardVisibility>().visible
    }
    fn keyboard_shown(&self) -> bool {
        self.resource::<KeyboardVisibility>().shown()
    }
    fn present_keyboard(&mut self, p: Option<Presentation>) {
        if present(&mut self.resource_mut::<KeyboardVisibility>(), p) {
            self.signal(KeyboardVisibilityChanged);
            tracing::info!(?p, "keyboard visibility");
        }
    }
    fn set_suggestion_bar(&mut self, shown: bool) {
        if set_bar(&mut self.resource_mut::<KeyboardVisibility>(), shown) {
            self.signal(KeyboardVisibilityChanged);
        }
    }
}

impl<W: Widget> KeyboardVisibilityExt for Context<'_, W> {
    fn keyboard_visible(&self) -> bool {
        self.resource::<KeyboardVisibility>().visible
    }
    fn keyboard_shown(&self) -> bool {
        self.resource::<KeyboardVisibility>().shown()
    }
    fn present_keyboard(&mut self, p: Option<Presentation>) {
        if present(&mut self.resource_mut::<KeyboardVisibility>(), p) {
            self.signal(KeyboardVisibilityChanged);
            tracing::info!(?p, "keyboard visibility");
        }
    }
    fn set_suggestion_bar(&mut self, shown: bool) {
        if set_bar(&mut self.resource_mut::<KeyboardVisibility>(), shown) {
            self.signal(KeyboardVisibilityChanged);
        }
    }
}

/// Show the full keyboard by the user's hand, e.g. from a nav corner-swipe
/// action: this forces it on (see [`crate::osk_mode`]) until a physical
/// keyboard is next attached or detached. Needs the
/// [`KeyboardModule`](crate::KeyboardModule) installed.
pub fn show_keyboard(app: &mut App) {
    if app.has_resource::<OskModeState>() {
        app.resource_mut::<OskModeState>().user_shown();
    }
    app.set_keyboard_visibility(true);
}

/// Hide the keyboard, e.g. on the way home, so its exclusive zone goes and
/// the app under it gets its full size back. Not a user override: the next
/// field focused shows it as the mode says. Needs the
/// [`KeyboardModule`](crate::KeyboardModule) installed.
pub fn hide_keyboard(app: &mut App) {
    app.set_keyboard_visibility(false);
}

/// Hide the keyboard by the user's hand, as flicking it away does: with a
/// physical keyboard attached it stays down (see [`crate::osk_mode`]).
pub fn dismiss_keyboard(app: &mut App) {
    if app.has_resource::<OskModeState>() {
        app.resource_mut::<OskModeState>().user_hid();
    }
    app.set_keyboard_visibility(false);
}

/// Whether the keyboard's keys show, not just its suggestion bar. False
/// without the [`KeyboardModule`](crate::KeyboardModule).
pub fn are_keys_visible(app: &App) -> bool {
    app.has_resource::<KeyboardVisibility>() && {
        let v = app.resource::<KeyboardVisibility>();
        v.visible && !v.compact
    }
}

/// Whether the keyboard shows: its keys, or its bar alone, wherever they
/// are. A host that has the keys lays out around them by this, again on each
/// [`KeyboardVisibilityChanged`]. False without the
/// [`KeyboardModule`](crate::KeyboardModule).
pub fn is_keyboard_visible(app: &App) -> bool {
    app.has_resource::<KeyboardVisibility>() && app.keyboard_shown()
}

/// On [`KeyboardVisibilityChanged`], broadcast [`ApplyKeyboardVisibility`] to
/// the root and every descendant so the surface widget re-applies `Display`.
fn on_keyboard_visibility_changed(app: &mut App, _: &KeyboardVisibilityChanged) {
    let mut targets = vec![app.root()];
    targets.extend(app.tree().descendants(app.root()));
    app.emit(ApplyKeyboardVisibility, targets);
}

/// Insert the visibility resource (starting hidden) and the signal→event bridge.
pub(crate) fn install(app: &mut App) {
    app.insert_resource(KeyboardVisibility::default());
    app.system(on_keyboard_visibility_changed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compact_keyboard_shows_only_with_its_bar() {
        let mut v = KeyboardVisibility::default();
        assert!(present(&mut v, Some(Presentation::Compact)));
        assert!(!v.shown());
        assert!(set_bar(&mut v, true));
        assert!(v.shown());
        assert!(set_bar(&mut v, false));
        assert!(!v.shown());
    }

    #[test]
    fn a_full_keyboard_shows_without_its_bar() {
        let mut v = KeyboardVisibility::default();
        assert!(present(&mut v, Some(Presentation::Full)));
        assert!(v.shown());
        assert!(!set_bar(&mut v, true), "no change in what shows");
        assert!(present(&mut v, Some(Presentation::Compact)));
        assert!(v.shown());
        assert!(present(&mut v, None));
        assert!(!v.shown());
        assert!(v.compact, "kept for the next show to set");
    }

    #[test]
    fn show_keyboard_forces_it_on() {
        let mut app = App::new();
        install(&mut app);
        app.insert_resource(OskModeState::default());
        show_keyboard(&mut app);
        assert!(app.keyboard_shown());
        assert!(!app.resource::<KeyboardVisibility>().compact);
        assert_eq!(
            app.resource::<OskModeState>().user,
            Some(crate::osk_mode::OskMode::ForceEnabled)
        );
        hide_keyboard(&mut app);
        assert!(!app.keyboard_shown());
        assert_eq!(
            app.resource::<OskModeState>().user,
            Some(crate::osk_mode::OskMode::ForceEnabled),
            "a programmatic hide is no gesture"
        );
    }
}
