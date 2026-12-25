use mecha_wayland::prelude::*;

use super::object::{INTERFACE, Progress};
use crate::ongoing_dbus::objects;

pub const ACTION_INVOKED: &str = "ActionInvoked";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressAction {
    Pause,
    Resume,
    Cancel,
}

impl ProgressAction {
    pub(super) const ALL: &[Self] = &[Self::Pause, Self::Resume, Self::Cancel];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|a| a.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Cancel => "cancel",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pause => "Pause",
            Self::Resume => "Resume",
            Self::Cancel => "Cancel",
        }
    }
}

pub struct ProgressActionTapped {
    pub notification_id: u32,
    pub action: ProgressAction,
}
impl Signal for ProgressActionTapped {}

pub fn on_action_tapped(app: &mut App, e: &ProgressActionTapped) {
    let body = (e.action.name(),);
    objects::emit_to_owner::<Progress, _>(app, e.notification_id, INTERFACE, ACTION_INVOKED, &body);
}
