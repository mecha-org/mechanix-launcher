//! Touch handling for the on-screen keyboard. Every touch on the keyboard
//! arrives here ([`attach`]), is resolved to a key (`resolve`, kept free of
//! widgets), tracked through press, slide and release (`tracker`), and turned
//! into keystrokes and [`KeyFeedback`] for the key widgets, which only draw.

mod defer;
mod flick;
mod flow;
mod glide;
mod glue;
pub(crate) mod long_press;
pub(crate) mod pad;
pub(crate) mod pointing_stick;
mod resolve;
mod tracker;

#[cfg(test)]
mod sim;

use mecha_wayland::prelude::*;

use crate::layout::{KeyAction, KeyFace, Keymap};
use crate::protocol::virtual_keyboard::keysym_text;
use crate::widget::key::Key;

pub(crate) use glue::{TouchState, abort, attach, bar_long_pressed, end_bar, long_pressed};
pub(crate) use tracker::TouchTracker;

/// The input layer's word to the UI: a key gained or lost the pressed state.
#[derive(Clone, Copy, Debug)]
pub(crate) enum KeyFeedback {
    /// The key is under the finger.
    Pressed { key: NodeId },
    /// The key is no longer under the finger.
    Released { key: NodeId },
}
impl Event for KeyFeedback {}

/// One key of a view, as the input layer sees it.
pub(crate) struct KeyEntry {
    /// The key's widget: its layout gives the key's rectangle.
    pub node: Handle<Key>,
    /// What the key does.
    pub action: KeyAction,
    /// The key's lowercase `a`-`z` letter, if it types one.
    pub letter: Option<char>,
    /// The key's long-press choices (lowercase), if any.
    pub choices: Vec<String>,
    /// What each choice does, in step with `choices`; empty when the choices
    /// type their own text.
    pub choice_actions: Vec<KeyAction>,
    /// Whether the key is hidden (the emoji key while emoji can't be
    /// typed): no touch lands on it.
    pub hidden: bool,
    /// For an emoji key that takes a skin tone, its untoned emoji: its
    /// choices are then that and its five toned forms, and picking one sets
    /// the skin tone of every such emoji.
    pub skin_tone_base: Option<String>,
    /// For any key drawn with an emoji that takes a skin tone, that emoji
    /// untoned: its face follows the tone picked. A key that does not type
    /// it (the people tab's 👋) only shows the tone; it offers none.
    pub toned_face: Option<String>,
}

impl KeyEntry {
    /// The entry for a spawned key with this action and long-press choices.
    pub(crate) fn new(node: Handle<Key>, action: KeyAction, choices: Vec<String>) -> Self {
        let letter = letter_of(&action);
        Self {
            node,
            action,
            letter,
            choices,
            choice_actions: Vec::new(),
            hidden: false,
            skin_tone_base: None,
            toned_face: None,
        }
    }

    /// The same entry for an emoji key that takes a skin tone: `base`
    /// untoned, `tones` its five toned forms, which with it are its choices.
    pub(crate) fn with_skin_tones(mut self, base: &str, tones: [String; 5]) -> Self {
        self.choices = std::iter::once(base.to_owned()).chain(tones).collect();
        self.choice_actions = Vec::new();
        self.skin_tone_base = Some(base.to_owned());
        self.toned_face = Some(base.to_owned());
        self
    }

    /// The same entry for a key drawn with `face`, an emoji that takes a
    /// skin tone, but not typing it: its face follows the tone picked.
    pub(crate) fn with_toned_face(mut self, face: &str) -> Self {
        self.toned_face = Some(face.to_owned());
        self
    }

    /// The same entry, its choices running `actions` instead of typing.
    pub(crate) fn with_choice_actions(mut self, actions: Vec<KeyAction>) -> Self {
        self.choice_actions = actions;
        self
    }
}

/// The single character a key's action types, if it types exactly one.
pub(crate) fn single_char(action: &KeyAction) -> Option<char> {
    let text = match action {
        KeyAction::EmitKeysym(ks) => keysym_text(*ks)?,
        KeyAction::EmitText(t) => t.clone(),
        _ => return None,
    };
    let mut chars = text.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

/// The lowercase letter a key types, counting only `a`-`z` (either case).
pub(crate) fn letter_of(action: &KeyAction) -> Option<char> {
    let c = single_char(action)?.to_ascii_lowercase();
    c.is_ascii_lowercase().then_some(c)
}

/// Per view, in keymap order: whether any of its keys types a letter.
pub(crate) fn letter_views(keymap: &Keymap) -> Vec<bool> {
    keymap
        .views
        .iter()
        .map(|v| v.keys().any(|k| letter_of(&k.action).is_some()))
        .collect()
}

/// The text a key's pop-up shows: its label, for a text-faced key that types
/// visible text. `None` for whitespace, control keys, icons and every
/// non-typing key.
pub(crate) fn popup_text(key: &crate::layout::Key) -> Option<String> {
    let KeyFace::Text(label) = &key.face else {
        return None;
    };
    let types = match &key.action {
        KeyAction::EmitKeysym(ks) => keysym_text(*ks),
        KeyAction::EmitText(t) => Some(t.clone()),
        _ => None,
    };
    types
        .filter(|t| !t.trim().is_empty())
        .map(|_| label.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{self, KeyFace, Keymap};

    /// The bundled keymap's key in `view` whose face is the text `face`.
    fn key<'a>(keymap: &'a Keymap, view: &str, face: &str) -> &'a layout::Key {
        keymap
            .view(view)
            .unwrap()
            .keys()
            .find(|k| matches!(&k.face, KeyFace::Text(t) if t == face))
            .unwrap_or_else(|| panic!("no `{face}` key in `{view}`"))
    }

    /// The bundled keymap's key in `view` with an icon face.
    fn icon_key<'a>(keymap: &'a Keymap, view: &str, icon: &str) -> &'a layout::Key {
        keymap
            .view(view)
            .unwrap()
            .keys()
            .find(|k| matches!(&k.face, KeyFace::Icon(i) if i == icon))
            .unwrap_or_else(|| panic!("no `{icon}` icon key in `{view}`"))
    }

    #[test]
    fn letter_of_counts_a_to_z_lowercased() {
        let keymap = layout::load_keymap();
        assert_eq!(letter_of(&key(&keymap, "base", "q").action), Some('q'));
        assert_eq!(letter_of(&key(&keymap, "symbols", "1").action), None);
        assert_eq!(letter_of(&key(&keymap, "base", ".").action), None);
        assert_eq!(letter_of(&key(&keymap, "base", " ").action), None);
    }

    #[test]
    fn letter_views_flags() {
        let keymap = layout::load_keymap();
        let flags = letter_views(&keymap);
        assert_eq!(flags.len(), keymap.views.len());
        let flag = |name: &str| flags[keymap.views.iter().position(|v| v.name == name).unwrap()];
        assert!(flag("base"));
        assert!(flag("terminal"));
        assert!(!flag("number"));
        assert!(!flag("symbols"));
    }

    #[test]
    fn popup_text_rules() {
        let keymap = layout::load_keymap();
        assert_eq!(popup_text(key(&keymap, "base", "a")), Some("a".to_string()));
        assert_eq!(
            popup_text(key(&keymap, "symbols", "1")),
            Some("1".to_string())
        );
        assert_eq!(popup_text(key(&keymap, "base", " ")), None);
        assert_eq!(
            popup_text(icon_key(&keymap, "base", "edit-clear-symbolic")),
            None
        );
        assert_eq!(
            popup_text(icon_key(&keymap, "base", "key-shift-symbolic")),
            None
        );
        assert_eq!(
            popup_text(icon_key(&keymap, "base", "key-enter-symbolic")),
            None
        );
    }
}
