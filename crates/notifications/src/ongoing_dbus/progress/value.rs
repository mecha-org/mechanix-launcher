use mecha_wayland::dbus::Value;

pub const PERCENT: &str = "Percent";
pub const PROCESSED_BYTES: &str = "ProcessedBytes";
pub const TOTAL_BYTES: &str = "TotalBytes";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProgressValues {
    pub percent: u32,
    pub processed_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressValue {
    Percent(u32),
    ProcessedBytes(u64),
    TotalBytes(u64),
}

impl ProgressValue {
    pub fn parse(name: &str, value: &Value) -> Option<Self> {
        match (name, value) {
            (PERCENT, Value::U32(percent)) => Some(Self::Percent((*percent).min(100))),
            (PROCESSED_BYTES, Value::U64(bytes)) => Some(Self::ProcessedBytes(*bytes)),
            (TOTAL_BYTES, Value::U64(bytes)) => Some(Self::TotalBytes(*bytes)),
            _ => None,
        }
    }

    pub fn apply(self, values: &mut ProgressValues) {
        match self {
            Self::Percent(percent) => values.percent = percent,
            Self::ProcessedBytes(bytes) => values.processed_bytes = bytes,
            Self::TotalBytes(bytes) => values.total_bytes = bytes,
        }
    }

    pub fn value(self) -> Value {
        match self {
            Self::Percent(percent) => Value::U32(percent),
            Self::ProcessedBytes(bytes) => Value::U64(bytes),
            Self::TotalBytes(bytes) => Value::U64(bytes),
        }
    }
}
