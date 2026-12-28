use std::fmt::{self, Display, Formatter};

#[derive(Clone, Copy)]
pub enum Unit {
    B,
    KB,
    MB,
    GB,
}

impl From<u64> for Unit {
    fn from(bytes: u64) -> Self {
        match bytes {
            0..1_000 => Unit::B,
            1_000..1_000_000 => Unit::KB,
            1_000_000..1_000_000_000 => Unit::MB,
            _ => Unit::GB,
        }
    }
}

impl Unit {
    fn divisor(self) -> f64 {
        match self {
            Unit::B => 1.0,
            Unit::KB => 1e3,
            Unit::MB => 1e6,
            Unit::GB => 1e9,
        }
    }
}

impl Display for Unit {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let symbol = match self {
            Unit::B => "B",
            Unit::KB => "KB",
            Unit::MB => "MB",
            Unit::GB => "GB",
        };
        f.write_str(symbol)
    }
}

pub struct Amount(pub u64, pub Unit);

impl Display for Amount {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Amount(bytes, unit) = self;
        let rounded = format!("{:.1}", *bytes as f64 / unit.divisor());
        let shown = rounded.strip_suffix(".0").unwrap_or(&rounded);
        f.write_str(shown)
    }
}
