//! What the keyboard does when a text field is focused, given whether a
//! physical keyboard is attached.
//!
//! Two constants set the behaviour; change them to taste:
//!
//! - [`OSK_MODE`]: [`OskMode::Auto`] follows the keyboards plugged in or paired
//!   ([`InputDevices`]): the full keyboard with none attached,
//!   [`ATTACHED_OSK`] with one.
//!   [`OskMode::ForceEnabled`] always shows the full keyboard,
//!   [`OskMode::ForceDisabled`] never shows it for a field.
//! - [`ATTACHED_OSK`]: what `Auto` shows with a physical keyboard attached:
//!   [`AttachedOsk::SuggestionsBar`] (just the suggestion bar, and only
//!   while the field gets suggestions, so not for passwords, numbers, ...)
//!   or [`AttachedOsk::Hidden`] (nothing).
//!
//! The user's gestures override [`OSK_MODE`] until a physical keyboard is
//! next attached or detached (any one, not just the first or the last), when
//! it applies again: showing the keyboard by hand (the nav's corner swipe)
//! forces it on, and flicking it away while a physical keyboard is attached
//! forces it off. With none attached, a flick only hides it until the field
//! is tapped again, as it always has. Gamepads change nothing.
//!
//! What counts as a physical keyboard is `input-devices`' to say: a udev
//! rule's `MECHANIX_INPUT_DEVICE` corrects it (a mouse's receiver that says
//! it is a keyboard). Without udev, none is ever attached, and `Auto` is the
//! full keyboard.

use input_devices::{DeviceAttached, DeviceDetached, InputDevices, InputDevicesModule, Kind};
use mecha_wayland::prelude::*;

use crate::protocol::input_method::InputMethodState;
use crate::visibility::KeyboardVisibilityExt;

/// How the keyboard answers a focused field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OskMode {
    /// The full keyboard without a physical one, [`ATTACHED_OSK`] with one.
    Auto,
    /// Always the full keyboard.
    ForceEnabled,
    /// Never shown for a field (the corner swipe still shows it, and forces
    /// it on).
    ForceDisabled,
}

/// What [`OskMode::Auto`] shows while a physical keyboard is attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachedOsk {
    /// Only the suggestion bar, while the field gets suggestions.
    SuggestionsBar,
    /// Nothing.
    Hidden,
}

/// The configured mode, which applies until the user overrides it with a
/// gesture, and again after each physical keyboard attach or detach.
pub const OSK_MODE: OskMode = OskMode::Auto;

/// What [`OskMode::Auto`] shows with a physical keyboard attached.
pub const ATTACHED_OSK: AttachedOsk = AttachedOsk::SuggestionsBar;

/// How a shown keyboard looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presentation {
    /// The keys, and the bars over them.
    Full,
    /// The suggestion bar only, and only while it shows.
    Compact,
}

/// The mode in force and what it depends on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OskModeState {
    pub(crate) configured: OskMode,
    pub(crate) attached_osk: AttachedOsk,
    /// The user's gesture, until the next attach or detach.
    pub(crate) user: Option<OskMode>,
    /// A physical keyboard is attached.
    pub(crate) attached: bool,
}
impl Resource for OskModeState {}

impl Default for OskModeState {
    fn default() -> Self {
        Self {
            configured: OSK_MODE,
            attached_osk: ATTACHED_OSK,
            user: None,
            attached: false,
        }
    }
}

impl OskModeState {
    /// The mode in force: the user's, else the configured one.
    pub(crate) fn mode(&self) -> OskMode {
        self.user.unwrap_or(self.configured)
    }

    /// What a focused field shows: `None` for nothing.
    pub(crate) fn field_presentation(&self) -> Option<Presentation> {
        match self.mode() {
            OskMode::ForceEnabled => Some(Presentation::Full),
            OskMode::ForceDisabled => None,
            OskMode::Auto if !self.attached => Some(Presentation::Full),
            OskMode::Auto => match self.attached_osk {
                AttachedOsk::SuggestionsBar => Some(Presentation::Compact),
                AttachedOsk::Hidden => None,
            },
        }
    }

    /// The user showed the keyboard by hand: force it on.
    pub(crate) fn user_shown(&mut self) {
        self.user = Some(OskMode::ForceEnabled);
    }

    /// The user flicked the keyboard away: with a physical keyboard
    /// attached, force it off. Without one, the next tap on the field
    /// brings it back, as ever.
    pub(crate) fn user_hid(&mut self) {
        if self.attached {
            self.user = Some(OskMode::ForceDisabled);
        }
    }

    /// A physical keyboard was attached or detached: whether one is attached
    /// now, and the user's override dropped, even if another stays attached.
    pub(crate) fn keyboards_changed(&mut self, attached: bool) {
        self.attached = attached;
        self.user = None;
    }
}

/// What a focused field shows now: the full keyboard without the state (a
/// bare test app).
pub(crate) fn field_presentation(app: &App) -> Option<Presentation> {
    if app.has_resource::<OskModeState>() {
        app.resource::<OskModeState>().field_presentation()
    } else {
        Some(Presentation::Full)
    }
}

fn on_attached(app: &mut App, e: &DeviceAttached) {
    if e.kind == Kind::Keyboard {
        follow_keyboards(app);
    }
}

fn on_detached(app: &mut App, e: &DeviceDetached) {
    if e.kind == Kind::Keyboard {
        follow_keyboards(app);
    }
}

fn follow_keyboards(app: &mut App) {
    let attached = app.resource::<InputDevices>().has(Kind::Keyboard);
    keyboards_changed(app, attached);
}

/// Drop the user's override and, with a field focused, re-apply the mode to
/// it.
fn keyboards_changed(app: &mut App, attached: bool) {
    app.resource_mut::<OskModeState>()
        .keyboards_changed(attached);
    tracing::info!(
        attached,
        "physical keyboards changed; osk mode back to the configured one"
    );
    let active =
        app.has_resource::<InputMethodState>() && app.resource::<InputMethodState>().current.active;
    if active {
        let p = field_presentation(app);
        app.present_keyboard(p);
    }
}

/// Follow the physical keyboards attached. Installs [`InputDevicesModule`]
/// (a no-op if the host has), so it goes after `RingModule`.
pub(crate) fn install(app: &mut App) {
    app.add_module(InputDevicesModule);
    // The ones there at startup raise no `DeviceAttached`.
    let attached = app.resource::<InputDevices>().has(Kind::Keyboard);
    app.resource_mut::<OskModeState>().attached = attached;
    app.system(on_attached).system(on_detached);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visibility::KeyboardVisibility;
    use OskMode::*;
    use Presentation::*;

    fn state(configured: OskMode, attached_osk: AttachedOsk, attached: bool) -> OskModeState {
        OskModeState {
            configured,
            attached_osk,
            attached,
            ..Default::default()
        }
    }

    #[test]
    fn the_mode_table() {
        for osk in [AttachedOsk::SuggestionsBar, AttachedOsk::Hidden] {
            let p = |mode, attached| state(mode, osk, attached).field_presentation();
            assert_eq!(p(ForceEnabled, false), Some(Full));
            assert_eq!(p(ForceEnabled, true), Some(Full));
            assert_eq!(p(ForceDisabled, false), None);
            assert_eq!(p(ForceDisabled, true), None);
            assert_eq!(p(Auto, false), Some(Full));
        }
        let auto = |osk| state(Auto, osk, true).field_presentation();
        assert_eq!(auto(AttachedOsk::SuggestionsBar), Some(Compact));
        assert_eq!(auto(AttachedOsk::Hidden), None);
    }

    #[test]
    fn the_shipped_default_is_auto() {
        let s = OskModeState::default();
        assert_eq!(s.mode(), OSK_MODE);
        assert_eq!(s.field_presentation(), Some(Full), "nothing attached");
    }

    #[test]
    fn gestures_override_until_the_next_attach_or_detach() {
        let mut s = state(Auto, AttachedOsk::SuggestionsBar, false);
        s.keyboards_changed(true);
        assert_eq!(s.field_presentation(), Some(Compact));
        s.user_shown();
        assert_eq!(s.field_presentation(), Some(Full));
        s.user_hid();
        assert_eq!(s.field_presentation(), None);
        s.keyboards_changed(false);
        assert_eq!(s.mode(), Auto, "dropped");
        assert_eq!(s.field_presentation(), Some(Full));
    }

    #[test]
    fn any_keyboard_change_drops_the_override_while_a_keyboard_stays() {
        // A second keyboard came or went.
        let mut s = state(Auto, AttachedOsk::SuggestionsBar, true);
        s.user_shown();
        s.keyboards_changed(true);
        assert_eq!(s.mode(), Auto);
        assert_eq!(s.field_presentation(), Some(Compact));
    }

    #[test]
    fn a_focused_field_follows_the_keyboards() {
        let mut app = App::new();
        app.insert_resource(KeyboardVisibility::default());
        app.insert_resource(InputMethodState::default());
        app.insert_resource(OskModeState {
            attached_osk: AttachedOsk::Hidden,
            ..Default::default()
        });
        keyboards_changed(&mut app, false);
        assert!(!app.keyboard_visible(), "no field, nothing shows");

        app.resource_mut::<InputMethodState>().current.active = true;
        keyboards_changed(&mut app, false);
        assert!(app.keyboard_visible());
        keyboards_changed(&mut app, true);
        assert!(!app.keyboard_visible());
        crate::show_keyboard(&mut app);
        assert!(app.keyboard_visible(), "forced on");
        keyboards_changed(&mut app, true);
        assert!(!app.keyboard_visible(), "the override dropped");
    }

    #[test]
    fn a_flick_without_a_physical_keyboard_records_nothing() {
        let mut s = OskModeState::default();
        s.user_hid();
        assert_eq!(s.user, None);
    }

    #[test]
    fn without_the_state_a_field_gets_the_full_keyboard() {
        assert_eq!(field_presentation(&App::new()), Some(Full));
    }
}
