//! What the dialog says for each kind of network, and which passwords
//! it sends.
//!
//! A password is checked as typed, never trimmed: spaces may be part of
//! it. NetworkManager would refuse one outside these rules anyway; the
//! dialog says why before sending.

use crate::signals::RequestKind;

/// Shown when NetworkManager asks again: the last password was wrong.
pub(super) const WRONG: &str = "Incorrect password. Try again.";
pub(super) const PSK_ERROR: &str = "Enter 8 to 63 characters";
pub(super) const SAE_ERROR: &str = "Enter the password";
pub(super) const WEP_ERROR: &str = "Enter 5 or 13 characters, or 10 or 26 hex digits";

/// The security, as the dialog names it under the network.
pub(super) fn security(kind: RequestKind) -> &'static str {
    match kind {
        RequestKind::Psk => "WPA/WPA2",
        RequestKind::Sae => "WPA3",
        RequestKind::Wep => "WEP",
    }
}

/// Whether `typed` can be sent for `kind`, or why not.
pub(super) fn check(kind: RequestKind, typed: &str) -> Result<(), &'static str> {
    let len = typed.len();
    let hex = typed.bytes().all(|b| b.is_ascii_hexdigit());
    let ok = match kind {
        // A passphrase, or the raw key in hex.
        RequestKind::Psk => (8..=63).contains(&len) || (len == 64 && hex),
        RequestKind::Sae => len > 0,
        // A key as text (40- or 104-bit), or in hex.
        RequestKind::Wep => {
            ((len == 5 || len == 13) && typed.is_ascii()) || ((len == 10 || len == 26) && hex)
        }
    };
    if ok {
        Ok(())
    } else {
        Err(match kind {
            RequestKind::Psk => PSK_ERROR,
            RequestKind::Sae => SAE_ERROR,
            RequestKind::Wep => WEP_ERROR,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RequestKind::*;

    #[test]
    fn wpa_takes_8_to_63_characters() {
        assert_eq!(check(Psk, "1234567"), Err(PSK_ERROR));
        assert_eq!(check(Psk, "12345678"), Ok(()));
        assert_eq!(check(Psk, &"a".repeat(63)), Ok(()));
        assert_eq!(check(Psk, &"a".repeat(65)), Err(PSK_ERROR));
    }

    #[test]
    fn wpa_takes_a_64_digit_hex_key() {
        assert_eq!(check(Psk, &"0123456789abcDEF".repeat(4)), Ok(()));
        assert_eq!(check(Psk, &"g".repeat(64)), Err(PSK_ERROR));
    }

    #[test]
    fn spaces_count() {
        assert_eq!(check(Psk, "  pass  "), Ok(()));
        assert_eq!(check(Psk, " pass "), Err(PSK_ERROR));
    }

    #[test]
    fn wpa3_takes_any_password() {
        assert_eq!(check(Sae, ""), Err(SAE_ERROR));
        assert_eq!(check(Sae, "a"), Ok(()));
        assert_eq!(check(Sae, &"a".repeat(200)), Ok(()));
    }

    #[test]
    fn wep_takes_a_key_as_text_or_hex() {
        for key in [
            "abcde",
            "abcdefghijklm",
            "0123456789",
            "0123456789abcdef0123456789",
        ] {
            assert_eq!(check(Wep, key), Ok(()), "{key}");
        }
        for key in ["abcd", "abcdefgh", "012345678g", "my secret phrase"] {
            assert_eq!(check(Wep, key), Err(WEP_ERROR), "{key}");
        }
    }

    /// Five bytes, but not ASCII: not a WEP key.
    #[test]
    fn wep_text_is_ascii() {
        assert_eq!("aéé".len(), 5);
        assert_eq!(check(Wep, "aéé"), Err(WEP_ERROR));
    }
}
