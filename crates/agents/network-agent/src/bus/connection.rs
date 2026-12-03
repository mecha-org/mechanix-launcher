//! A connection's settings, as `GetSecrets` sends them, and the request
//! for the dialog read from them.
//!
//! Only Wi-Fi passwords are asked for: WPA/WPA2 and WPA3 personal, and
//! WEP. Anything else (802.1X, VPNs, …) is refused, as is any request
//! that may not show a dialog.

use std::collections::HashMap;

use mecha_wayland::dbus::Decode;
use mecha_wayland::prelude::*;

use crate::signals::{Request, RequestKind};

/// `a{sa{sv}}`: setting name → its properties.
pub(crate) type Settings = HashMap<String, PropMap>;

/// The setting that holds a Wi-Fi network's password.
pub(crate) const WIRELESS_SECURITY: &str = "802-11-wireless-security";

/// `wep-key-type`: the WEP secret is a key, not a passphrase. Unset
/// means either; 2 a passphrase.
pub(crate) const WEP_KEY: u32 = 1;

/// `GetSecrets` flag: the user may be asked.
pub(crate) const ALLOW_INTERACTION: u32 = 0x1;
/// `GetSecrets` flag: the secret NetworkManager had was wrong.
pub(crate) const REQUEST_NEW: u32 = 0x2;

/// Why no dialog asks for the secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Not a secret the dialog asks for.
    Unsupported,
    /// The user may not be asked now (an automatic connection).
    NoInteraction,
}

// TODO: ask for VPN secrets (the `vpn` setting) and Wi-Fi enterprise
// (802.1X) credentials, which are refused as `Unsupported` for now.
/// What to ask the user, for `GetSecrets(connection, _, setting, _, flags)`.
pub(crate) fn request(
    connection: &Settings,
    setting: &str,
    flags: u32,
) -> Result<Request, Refusal> {
    if setting != WIRELESS_SECURITY {
        return Err(Refusal::Unsupported);
    }
    let kind = match key_mgmt(connection).as_deref() {
        Some("wpa-psk") => RequestKind::Psk,
        Some("sae") => RequestKind::Sae,
        Some("none") if wep_key_type(connection) == Some(WEP_KEY) => RequestKind::WepKey,
        Some("none") => RequestKind::Wep,
        _ => return Err(Refusal::Unsupported),
    };
    let ssid = ssid(connection).ok_or(Refusal::Unsupported)?;
    if flags & ALLOW_INTERACTION == 0 {
        return Err(Refusal::NoInteraction);
    }
    Ok(Request {
        ssid,
        kind,
        retry: flags & REQUEST_NEW != 0,
    })
}

/// The [`WIRELESS_SECURITY`] key `kind`'s password is answered under:
/// for WEP, the key at `wep-tx-keyidx`. `None` for an index past 3,
/// which NetworkManager does not allow.
pub(crate) fn secret_key(connection: &Settings, kind: RequestKind) -> Option<&'static str> {
    match kind {
        RequestKind::Psk | RequestKind::Sae => Some("psk"),
        RequestKind::Wep | RequestKind::WepKey => match wep_tx_keyidx(connection).unwrap_or(0) {
            0 => Some("wep-key0"),
            1 => Some("wep-key1"),
            2 => Some("wep-key2"),
            3 => Some("wep-key3"),
            _ => None,
        },
    }
}

/// `setting.key` as a `T`; `None` if absent or of another type.
fn get<T: Decode>(connection: &Settings, setting: &str, key: &str) -> Option<T> {
    connection.get(setting)?.get_as(key)?.ok()
}

/// The connection's name, as `nmcli` shows it.
pub(crate) fn id(connection: &Settings) -> Option<String> {
    get(connection, "connection", "id")
}

/// The Wi-Fi network's name. An SSID is bytes, usually UTF-8.
pub(crate) fn ssid(connection: &Settings) -> Option<String> {
    get::<Vec<u8>>(connection, "802-11-wireless", "ssid")
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// The Wi-Fi security: `none` (WEP), `wpa-psk`, `sae`, `wpa-eap`, …
pub(crate) fn key_mgmt(connection: &Settings) -> Option<String> {
    get(connection, WIRELESS_SECURITY, "key-mgmt")
}

/// Which of the four WEP keys is used; 0 when absent.
pub(crate) fn wep_tx_keyidx(connection: &Settings) -> Option<u32> {
    get(connection, WIRELESS_SECURITY, "wep-tx-keyidx")
}

/// How a WEP secret is read: [`WEP_KEY`] a key, 2 a passphrase. Absent
/// when unset.
pub(crate) fn wep_key_type(connection: &Settings) -> Option<u32> {
    get(connection, WIRELESS_SECURITY, "wep-key-type")
}

#[cfg(test)]
mod tests;
