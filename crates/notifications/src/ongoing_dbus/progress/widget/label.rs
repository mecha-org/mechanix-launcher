use mecha_wayland::mechanix_widgets::{self as mw};
use mecha_wayland::prelude::*;

use crate::style::text;

use super::units::{Amount, Unit};

pub fn text(content: String) -> mw::TextBuilder {
    mw::text(content)
        .variant(text::CARD_BODY.variant)
        .color(text::CARD_BODY.color)
        .max_lines(1)
        .overflow(TextOverflow::Ellipsis)
}

pub fn bytes_label(processed: u64, total: u64) -> String {
    if total > 0 {
        let unit = Unit::from(total);
        return format!(
            "{} of {} {unit}",
            Amount(processed, unit),
            Amount(total, unit)
        );
    }
    if processed > 0 {
        let unit = Unit::from(processed);
        return format!("{} {unit}", Amount(processed, unit));
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::bytes_label;

    #[test]
    fn labels() {
        assert_eq!(bytes_label(38_400_000, 60_000_000), "38.4 of 60 MB");
        assert_eq!(bytes_label(0, 60_000_000), "0 of 60 MB");
        assert_eq!(bytes_label(512, 2_500_000_000), "0 of 2.5 GB");
        assert_eq!(bytes_label(38_400_000, 0), "38.4 MB");
        assert_eq!(bytes_label(0, 0), "");
    }
}
