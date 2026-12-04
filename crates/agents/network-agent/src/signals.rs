//! What the agent's parts say to each other, and the request they carry.
//!
//! The bus side raises [`SecretsRequested`] and [`SecretsCancelled`]; the
//! dialog answers with [`SecretsAnswer`].

use mecha_wayland::prelude::*;

/// The secret NetworkManager asks for, by the network's security.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    /// WPA/WPA2 personal (`wpa-psk`): 8 to 63 characters, or 64 hex digits.
    Psk,
    /// WPA3 personal (`sae`): any non-empty password.
    Sae,
    /// WEP (`key-mgmt` `none`) with `wep-key-type` unset or 2: 1 to 64
    /// characters. NetworkManager uses a key-shaped one as the key (unset
    /// only) and hashes anything else into one, as a passphrase.
    Wep,
    /// WEP with `wep-key-type` 1: a key of 5 or 13 characters, or 10 or
    /// 26 hex digits.
    WepKey,
}

/// A Wi-Fi password to ask the user for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The network's name.
    pub ssid: String,
    pub kind: RequestKind,
    /// The last password was wrong: NetworkManager asks for a new one.
    pub retry: bool,
}

/// Ask the user for `request`'s password. Answer with [`SecretsAnswer`].
#[derive(Debug, Clone)]
pub struct SecretsRequested {
    pub id: u64,
    pub request: Request,
}
impl Signal for SecretsRequested {}

/// NetworkManager no longer waits for request `id`: close its dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecretsCancelled {
    pub id: u64,
}
impl Signal for SecretsCancelled {}

/// The user's answer to request `id`.
#[derive(Debug)]
pub struct SecretsAnswer {
    pub id: u64,
    pub reply: Reply,
}
impl Signal for SecretsAnswer {}

/// What the user did.
#[derive(Debug)]
pub enum Reply {
    /// The password, as typed. Wiped when dropped; never logged.
    Password(Secret),
    /// ✕, or the sheet dragged down.
    Cancel,
}
