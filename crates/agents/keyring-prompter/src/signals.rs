//! What the bus side and the dialog say to each other.
//!
//! The bus side raises [`PromptShown`] and [`PromptClosed`]; the dialog
//! answers with [`PromptAnswered`]. A prompt is known by the id the bus
//! side gave the client asking: the same while that client keeps asking
//! (a wrong password asked again), a new one for the next client.

use mecha_wayland::prelude::*;

/// What a prompt asks for: gcr's prompt types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A password, or a new one, typed twice.
    Password,
    /// Whether to go ahead.
    Confirm,
}

impl Kind {
    /// The `type` argument of `PerformPrompt`.
    pub(crate) fn parse(s: &str) -> Option<Kind> {
        match s {
            "password" => Some(Kind::Password),
            "confirm" => Some(Kind::Confirm),
            _ => None,
        }
    }
}

/// A prompt's properties, gcr's `GcrPrompt` ones the dialog shows. Each
/// `PerformPrompt` brings only those that changed: they last from one
/// prompt to the next for the same client.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Properties {
    /// The window's title: the heading when there is no message.
    pub title: String,
    /// The heading.
    pub message: String,
    /// What is asked, at more length.
    pub description: String,
    /// What went wrong last time: a wrong password, say.
    pub warning: String,
    /// The password is a new one: typed twice, the two must match.
    pub password_new: bool,
    /// A checkbox's label; none without it.
    pub choice_label: String,
    /// Whether the checkbox is ticked: set by the client, then the user.
    pub choice_chosen: bool,
    /// What going ahead and backing out are called, by the client.
    pub continue_label: String,
    pub cancel_label: String,
}

impl Properties {
    /// Take the properties `changed` sets. Unknown ones, or ones of the
    /// wrong type, are left: gcr's prompts may grow.
    pub(crate) fn update(&mut self, changed: &PropMap) {
        let text = |key: &str, field: &mut String| {
            if let Some(Ok(value)) = changed.get_as::<String>(key) {
                *field = value;
            }
        };
        text("title", &mut self.title);
        text("message", &mut self.message);
        text("description", &mut self.description);
        text("warning", &mut self.warning);
        text("choice-label", &mut self.choice_label);
        text("continue-label", &mut self.continue_label);
        text("cancel-label", &mut self.cancel_label);
        let flag = |key: &str, field: &mut bool| {
            if let Some(Ok(value)) = changed.get_as::<bool>(key) {
                *field = value;
            }
        };
        flag("password-new", &mut self.password_new);
        flag("choice-chosen", &mut self.choice_chosen);
    }
}

/// Show prompt `id` as `kind`: anew, or again for the same client.
#[derive(Debug, Clone)]
pub struct PromptShown {
    pub id: u64,
    pub kind: Kind,
    pub properties: Properties,
}
impl Signal for PromptShown {}

/// Prompt `id` is over: its client stopped, or left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromptClosed {
    pub id: u64,
}
impl Signal for PromptClosed {}

/// What the user answered.
#[derive(Debug)]
pub enum Answer {
    /// The password, typed: wiped when dropped.
    Password(Secret),
    /// Go ahead: a confirm prompt's yes.
    Yes,
    /// Back out, at any prompt.
    No,
}

/// The user answered prompt `id`, with the checkbox as it was left.
#[derive(Debug)]
pub struct PromptAnswered {
    pub id: u64,
    pub answer: Answer,
    pub choice_chosen: bool,
}
impl Signal for PromptAnswered {}
