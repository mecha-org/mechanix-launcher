use mecha_wayland::dbus::Value;

use super::object::Progress;

pub const PERCENT: &str = "Percent";
pub const PROCESSED_BYTES: &str = "ProcessedBytes";
pub const TOTAL_BYTES: &str = "TotalBytes";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressKind {
    Percent(u32),
    ProcessedBytes(u64),
    TotalBytes(u64),
}

impl ProgressKind {
    pub fn parse(name: &str, value: &Value) -> Option<Self> {
        match (name, value) {
            (PERCENT, Value::U32(percent)) => Some(Self::Percent((*percent).min(100))),
            (PROCESSED_BYTES, Value::U64(bytes)) => Some(Self::ProcessedBytes(*bytes)),
            (TOTAL_BYTES, Value::U64(bytes)) => Some(Self::TotalBytes(*bytes)),
            _ => None,
        }
    }

    pub fn apply(self, progress: &mut Progress) {
        match self {
            Self::Percent(percent) => progress.percent = percent,
            Self::ProcessedBytes(bytes) => progress.processed_bytes = bytes,
            Self::TotalBytes(bytes) => progress.total_bytes = bytes,
        }
    }

    pub fn value(&self) -> Value {
        match self {
            Self::Percent(percent) => Value::U32(*percent),
            Self::ProcessedBytes(bytes) => Value::U64(*bytes),
            Self::TotalBytes(bytes) => Value::U64(*bytes),
        }
    }
}
