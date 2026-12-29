use std::num::NonZeroU64;

use mecha_wayland::dbus::Value;

use super::item_unit::ItemUnit;

pub const PERCENT: &str = "Percent";
pub const PROCESSED_BYTES: &str = "ProcessedBytes";
pub const TOTAL_BYTES: &str = "TotalBytes";
pub const PROCESSED_ITEMS: &str = "ProcessedItems";
pub const TOTAL_ITEMS: &str = "TotalItems";
pub const ITEM_UNIT: &str = "ItemUnit";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub processed: u64,
    pub total: Option<NonZeroU64>,
}

impl Count {
    pub fn new(processed: u64, total: u64) -> Self {
        Self {
            processed,
            total: NonZeroU64::new(total),
        }
    }

    pub fn filled(self) -> Option<f32> {
        let total = self.total?.get();
        let ratio = self.processed as f64 / total as f64;
        Some((ratio * 100.0).min(100.0) as f32)
    }

    fn set(&mut self, part: CountPart) {
        match part {
            CountPart::Processed(n) => self.processed = n,
            CountPart::Total(n) => self.total = NonZeroU64::new(n),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountPart {
    Processed(u64),
    Total(u64),
}

impl CountPart {
    fn value(self) -> Value {
        match self {
            Self::Processed(n) | Self::Total(n) => Value::U64(n),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProgressValues {
    pub percent: Count,
    pub bytes: Count,
    pub items: Count,
    pub item_unit: ItemUnit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressValue {
    Percent(u32),
    Bytes(CountPart),
    Items(CountPart),
    ItemUnit(ItemUnit),
}

impl ProgressValue {
    pub fn parse(name: &str, value: &Value) -> Option<Self> {
        match (name, value) {
            (PERCENT, Value::U32(percent)) => Some(Self::Percent((*percent).min(100))),
            (PROCESSED_BYTES, Value::U64(n)) => Some(Self::Bytes(CountPart::Processed(*n))),
            (TOTAL_BYTES, Value::U64(n)) => Some(Self::Bytes(CountPart::Total(*n))),
            (PROCESSED_ITEMS, Value::U64(n)) => Some(Self::Items(CountPart::Processed(*n))),
            (TOTAL_ITEMS, Value::U64(n)) => Some(Self::Items(CountPart::Total(*n))),
            (ITEM_UNIT, Value::Str(unit)) => Some(Self::ItemUnit(ItemUnit::from(unit.as_str()))),
            _ => None,
        }
    }

    pub fn apply(self, values: &mut ProgressValues) {
        match self {
            Self::Percent(percent) => values.percent = Count::new(percent.into(), 100),
            Self::Bytes(part) => values.bytes.set(part),
            Self::Items(part) => values.items.set(part),
            Self::ItemUnit(unit) => values.item_unit = unit,
        }
    }

    pub fn value(self) -> Value {
        match self {
            Self::Percent(percent) => Value::U32(percent),
            Self::Bytes(part) | Self::Items(part) => part.value(),
            Self::ItemUnit(unit) => Value::from(unit.name()),
        }
    }
}
