use mecha_wayland::dbus::Value;

use super::action_set::ActionSet;
use super::object::Progress;
use super::value::ProgressValue;

pub const ACTIONS: &str = "Actions";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressKind {
    Value(ProgressValue),
    Actions(ActionSet),
}

impl ProgressKind {
    pub fn parse(name: &str, value: &Value) -> Option<Self> {
        match (name, value) {
            (ACTIONS, Value::Array { items, .. }) => Some(Self::Actions(ActionSet::parse(items))),
            _ => ProgressValue::parse(name, value).map(Self::Value),
        }
    }

    pub fn apply(self, progress: &mut Progress) {
        match self {
            Self::Value(value) => value.apply(&mut progress.values),
            Self::Actions(actions) => progress.actions = actions,
        }
    }

    pub fn value(self) -> Value {
        match self {
            Self::Value(value) => value.value(),
            Self::Actions(actions) => actions.value(),
        }
    }
}
