//! What the agent's parts say to each other, and the request they carry.

/// The secret NetworkManager asks for, by the network's security.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    /// WPA/WPA2 personal (`wpa-psk`): 8 to 63 characters, or 64 hex digits.
    Psk,
    /// WPA3 personal (`sae`): any non-empty password.
    Sae,
    /// WEP (`key-mgmt` `none`).
    Wep,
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
