use mecha_wayland::dbus::Value;

use crate::ongoing_dbus::interface::OngoingError;

pub const PERCENT: &str = "Percent";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressKind {
    Percent(u32),
}

impl ProgressKind {
    pub fn parse(name: &str, value: &Value) -> Result<Self, OngoingError> {
        match (name, value) {
            (PERCENT, Value::U32(percent)) => Ok(Self::Percent((*percent).min(100))),
            (PERCENT, _) => Err(OngoingError::InvalidValue("Percent is a u32")),
            _ => Err(OngoingError::UnknownMember),
        }
    }

    pub fn value(&self) -> Value {
        match self {
            Self::Percent(percent) => Value::U32(*percent),
        }
    }
}
