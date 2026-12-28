//! What the dialog says for each request, and how it reads an answer.

use crate::signals::{RequestKind, format_passkey, valid_passkey, valid_pin};

mod services;

use services::service_name;

pub(super) const PIN_ERROR: &str = "Enter 1 to 16 letters or digits";
pub(super) const PASSKEY_ERROR: &str = "Enter up to 6 digits";

/// Digits in a passkey.
const PASSKEY_LEN: usize = 6;

/// What the request asks to be typed, if anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Entry {
    Pin,
    Passkey,
}

pub(super) fn entry(kind: &RequestKind) -> Option<Entry> {
    match kind {
        RequestKind::PinCode => Some(Entry::Pin),
        RequestKind::Passkey => Some(Entry::Passkey),
        _ => None,
    }
}

pub(super) fn title(kind: &RequestKind) -> &'static str {
    match kind {
        RequestKind::Service(_) => "Bluetooth connection",
        _ => "Bluetooth pairing",
    }
}

/// `device`: the name shown for the device asking.
pub(super) fn message(kind: &RequestKind, device: &str) -> String {
    match kind {
        RequestKind::PinCode => "Enter the device's PIN.".into(),
        RequestKind::Passkey => "Enter the passkey shown on the device.".into(),
        RequestKind::Confirmation(_) => {
            format!("Make sure this code matches the one shown on {device}.")
        }
        RequestKind::Authorization => {
            "This device has requested to pair. Only pair with devices you recognise.".into()
        }
        RequestKind::Service(uuid) => match service_name(uuid) {
            Some(name) => format!("This device wants to use {name}."),
            None => format!("This device wants to use service {uuid}."),
        },
        RequestKind::DisplayPinCode(_) => "Enter this PIN on the device.".into(),
        RequestKind::DisplayPasskey { .. } => {
            format!("Type this code on {device}, then press ‘Enter’ to pair")
        }
    }
}

/// The code shown big, if the request has one.
pub(super) fn code(kind: &RequestKind) -> Option<String> {
    match kind {
        RequestKind::Confirmation(passkey) | RequestKind::DisplayPasskey { passkey, .. } => {
            Some(format_passkey(*passkey))
        }
        RequestKind::DisplayPinCode(pin) => Some(pin.clone()),
        _ => None,
    }
}

/// How much of the shown passkey the device has typed.
pub(super) fn progress(kind: &RequestKind) -> Option<String> {
    match kind {
        RequestKind::DisplayPasskey { entered, .. } if *entered > 0 => {
            let typed = usize::from(*entered).min(PASSKEY_LEN);
            Some(format!("{typed} of {PASSKEY_LEN} digits typed"))
        }
        _ => None,
    }
}

/// A typed PIN, or why it can't be sent.
pub(super) fn read_pin(typed: &str) -> Result<String, &'static str> {
    let pin = typed.trim();
    if valid_pin(pin) {
        Ok(pin.to_owned())
    } else {
        Err(PIN_ERROR)
    }
}

/// A typed passkey, or why it can't be sent.
pub(super) fn read_passkey(typed: &str) -> Result<u32, &'static str> {
    let digits = typed.trim();
    if digits.is_empty()
        || digits.len() > PASSKEY_LEN
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(PASSKEY_ERROR);
    }
    digits
        .parse()
        .ok()
        .filter(|p| valid_passkey(*p))
        .ok_or(PASSKEY_ERROR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unnamed_service_shows_its_uuid() {
        assert_eq!(
            message(&RequestKind::Service("x".into()), "Phone"),
            "This device wants to use service x."
        );
    }

    #[test]
    fn a_code_to_confirm_names_the_device() {
        assert_eq!(
            message(&RequestKind::Confirmation(482_913), "Car Audio CX-200"),
            "Make sure this code matches the one shown on Car Audio CX-200."
        );
    }

    #[test]
    fn a_code_to_type_names_the_device() {
        let kind = RequestKind::DisplayPasskey {
            passkey: 482_913,
            entered: 0,
        };
        assert_eq!(
            message(&kind, "Pixel 9"),
            "Type this code on Pixel 9, then press ‘Enter’ to pair"
        );
    }

    #[test]
    fn a_pairing_to_allow_warns_to_know_the_device() {
        assert_eq!(
            message(&RequestKind::Authorization, "Sony WH-1000XM5"),
            "This device has requested to pair. Only pair with devices you recognise."
        );
    }

    #[test]
    fn passkeys_are_up_to_six_digits() {
        assert_eq!(read_passkey("042"), Ok(42));
        assert_eq!(read_passkey(" 999999 "), Ok(999_999));
        assert_eq!(read_passkey(""), Err(PASSKEY_ERROR));
        assert_eq!(read_passkey("1234567"), Err(PASSKEY_ERROR));
        assert_eq!(read_passkey("12a"), Err(PASSKEY_ERROR));
        assert_eq!(read_passkey("-1"), Err(PASSKEY_ERROR));
    }

    #[test]
    fn pins_are_trimmed_and_checked() {
        assert_eq!(read_pin(" 0000 "), Ok("0000".into()));
        assert_eq!(read_pin("12 34"), Err(PIN_ERROR));
        assert_eq!(read_pin(""), Err(PIN_ERROR));
    }

    #[test]
    fn codes_and_progress() {
        let shown = RequestKind::DisplayPasskey {
            passkey: 42,
            entered: 0,
        };
        assert_eq!(code(&shown).as_deref(), Some("000 042"));
        assert_eq!(progress(&shown), None);
        let typing = RequestKind::DisplayPasskey {
            passkey: 42,
            entered: 3,
        };
        assert_eq!(progress(&typing).as_deref(), Some("3 of 6 digits typed"));
        assert_eq!(
            code(&RequestKind::Confirmation(123_456)).as_deref(),
            Some("123 456")
        );
        assert_eq!(
            code(&RequestKind::DisplayPinCode("0000".into())).as_deref(),
            Some("0000")
        );
        assert_eq!(code(&RequestKind::Authorization), None);
    }
}
