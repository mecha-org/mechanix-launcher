//! The signals between the agent's parts, and the request they carry.
//!
//! The bus side raises [`PushRequested`] and [`PushCancelled`]; the
//! dialog answers with [`PushAnswer`].

use mecha_wayland::prelude::*;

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
