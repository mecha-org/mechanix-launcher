//! The signals between the agent's parts, and the request they carry.
//!
//! The bus side raises [`PushRequested`], [`PushDevice`] and
//! [`PushCancelled`]; the dialog answers with [`PushAnswer`]. An accepted
//! file then ends as [`FileReceived`] or [`FileFailed`].

use std::path::PathBuf;

use mecha_wayland::prelude::*;

/// The device sending, as the dialog shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// `XX:XX:XX:XX:XX:XX`.
    pub address: String,
    /// `Alias`, which falls back to `Name`, else the address.
    pub name: String,
    /// A freedesktop icon name, e.g. `phone`.
    pub icon: Option<String>,
}

/// The file a device pushes, as the dialog shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    /// The name it is saved under: the sender's, without any folder.
    pub name: String,
    /// In bytes; `None` when the sender did not say.
    pub size: Option<u64>,
}

/// One `AuthorizePush` from obexd.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Tells this request from the ones before and after it.
    pub id: u64,
    /// Its `org.bluez.obex.Transfer1` object.
    pub transfer: ObjectPath,
    pub file: FileInfo,
    /// By its address until bluetoothd names it; `None` if obexd did not
    /// say who sends.
    pub device: Option<DeviceInfo>,
}

/// The dialog's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Accept,
    /// Refuse: `org.bluez.obex.Error.Rejected`.
    Reject,
}

/// A file waits to be accepted: answer with [`PushAnswer`].
#[derive(Debug, Clone)]
pub struct PushRequested(pub Request);
impl Signal for PushRequested {}

/// The sending device was found in bluetoothd: its name and icon, where
/// the request raised had only its address.
#[derive(Debug, Clone)]
pub struct PushDevice {
    pub id: u64,
    pub device: DeviceInfo,
}
impl Signal for PushDevice {}

/// obexd cancelled the request, or it can no longer be answered.
#[derive(Debug, Clone)]
pub struct PushCancelled {
    pub id: u64,
}
impl Signal for PushCancelled {}

/// Answer the request with this id.
#[derive(Debug, Clone)]
pub struct PushAnswer {
    pub id: u64,
    pub reply: Reply,
}
impl Signal for PushAnswer {}

/// The files one answer accepted: the rest of the session's with the
/// first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    /// The request the user answered.
    pub id: u64,
    /// The name of the device sending, as the dialog showed it.
    pub device: Option<String>,
}

/// An accepted file has arrived whole, and is in the user's downloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReceived {
    /// The request it was accepted with.
    pub id: u64,
    pub share: Share,
    /// The sender's name for it.
    pub name: String,
    /// Where it is: under another name if its own was taken.
    pub path: PathBuf,
}
impl Signal for FileReceived {}

/// An accepted file did not arrive, or could not be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFailed {
    /// The request it was accepted with.
    pub id: u64,
    pub share: Share,
    /// The sender's name for it.
    pub name: String,
}
impl Signal for FileFailed {}
