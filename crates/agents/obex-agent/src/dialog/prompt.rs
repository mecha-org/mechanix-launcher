//! What the dialog says.

pub(super) const TITLE: &str = "Receive file";

pub(super) const MESSAGE: &str =
    "This device wants to send you a file. Accepting also receives any other files it sends now.";

/// The name shown when obexd did not say who sends.
pub(super) const UNKNOWN_DEVICE: &str = "Unknown device";

/// A size as people read it: decimal units, one decimal past bytes
/// (`2.1 MB`), as GNOME's Files shows them.
pub(super) fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return if bytes == 1 {
            "1 byte".into()
        } else {
            format!("{bytes} bytes")
        };
    }
    let mut size = bytes as f64 / 1000.0;
    let mut unit = 0;
    while size >= 999.95 && unit < UNITS.len() - 1 {
        size /= 1000.0;
        unit += 1;
    }
    format!("{size:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_sizes_are_bytes() {
        assert_eq!(format_size(0), "0 bytes");
        assert_eq!(format_size(1), "1 byte");
        assert_eq!(format_size(999), "999 bytes");
    }

    #[test]
    fn larger_sizes_take_one_decimal() {
        assert_eq!(format_size(1000), "1.0 kB");
        assert_eq!(format_size(2_100_000), "2.1 MB");
        assert_eq!(format_size(3_500_000_000), "3.5 GB");
    }

    #[test]
    fn a_size_that_rounds_up_takes_the_next_unit() {
        assert_eq!(format_size(999_999), "1.0 MB");
    }

    #[test]
    fn the_largest_unit_is_terabytes() {
        assert_eq!(format_size(5_000_000_000_000_000), "5000.0 TB");
    }
}
