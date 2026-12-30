use mecha_wayland::dbus::{BusName, ObjectPath};
use mecha_wayland::prelude::*;

use super::object::{INTERFACE, Progress};
use crate::invoke::{self, Invoked};
use crate::notification_store::NotificationStore;
use crate::ongoing_dbus::bus;
use crate::ongoing_dbus::object::OngoingObject;

pub const ACTION_INVOKED: &str = "ActionInvoked";
const MAX_FINISH_ACTIONS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressAction {
    Pause,
    Resume,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishAction {
    name: String,
    label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionType {
    Running(ProgressAction),
    Finish(FinishAction),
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

impl FinishAction {
    pub fn parse(sent: Vec<(String, String)>) -> Vec<Self> {
        let mut actions: Vec<Self> = Vec::new();
        for (name, label) in sent {
            if name.is_empty() || label.is_empty() {
                continue;
            }
            if actions.iter().any(|action| action.name == name) {
                continue;
            }
            actions.push(Self { name, label });
        }
        actions.truncate(MAX_FINISH_ACTIONS);
        actions
    }
}

impl ActionType {
    pub fn name(&self) -> &str {
        match self {
            Self::Running(action) => action.name(),
            Self::Finish(action) => &action.name,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Running(action) => action.label(),
            Self::Finish(action) => &action.label,
        }
    }
}

pub struct ProgressActionTapped {
    pub notification_id: u32,
    pub action: ActionType,
}
impl Signal for ProgressActionTapped {}

#[derive(Debug, Clone, PartialEq)]
pub struct ProgressInvoked {
    owner: BusName,
    object: ObjectPath,
    action: ActionType,
}

impl ProgressInvoked {
    pub fn send(self, app: &mut App, token: Option<String>) {
        let body = (self.action.name(), token.unwrap_or_default());
        bus::emit_to(
            app,
            self.owner,
            self.object,
            INTERFACE,
            ACTION_INVOKED,
            &body,
        );
    }
}

pub fn on_action_tapped(app: &mut App, e: &ProgressActionTapped) {
    let id = e.notification_id;
    let Some(owner) = bus::owner(app, id) else {
        return;
    };
    let Some(object) = bus::object_path(Progress::SEGMENT, id) else {
        return;
    };
    let invoked = ProgressInvoked {
        owner,
        object,
        action: e.action.clone(),
    };
    match &e.action {
        ActionType::Running(_) => invoked.send(app, None),
        ActionType::Finish(_) => {
            let app_name = app_name(app, id);
            invoke::invoke(app, id, &app_name, Invoked::Progress(invoked));
        }
    }
}

fn app_name(app: &App, id: u32) -> String {
    let store = app.resource::<NotificationStore>();
    store
        .get(id)
        .map(|entry| entry.notification.app_name.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_card_takes_three_distinct_labelled_actions() {
        let sent = [
            ("open", "Open"),
            ("open", "Again"),
            ("blank", ""),
            ("share", "Share"),
            ("retry", "Retry"),
            ("more", "More"),
        ]
        .map(|(name, label)| (name.to_owned(), label.to_owned()));
        let actions = FinishAction::parse(sent.to_vec());
        let names: Vec<&str> = actions.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["open", "share", "retry"]);
    }
}
