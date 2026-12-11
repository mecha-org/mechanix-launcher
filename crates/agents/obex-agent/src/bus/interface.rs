//! The D-Bus names the agent uses: where it is exported, the interface
//! obexd calls, and the errors it answers with.

use mecha_wayland::prelude::*;

pub(crate) const OBEX: &str = "org.bluez.obex";
/// A push in progress, for its name and size.
pub(crate) const TRANSFER_IFACE: &str = "org.bluez.obex.Transfer1";

/// Where the agent is exported.
pub const AGENT_PATH: &str = "/org/mechanix/obex/Agent";
pub(crate) const AGENT_IFACE: &str = "org.bluez.obex.Agent1";

/// The user said no, or the file could not be read.
pub(crate) const REJECTED: &str = "org.bluez.obex.Error.Rejected";
/// The request was dropped before it was answered.
pub(crate) const CANCELED: &str = "org.bluez.obex.Error.Canceled";
pub(crate) const ACCESS_DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";

/// `org.bluez.obex.Agent1`, as obexd calls it.
pub(crate) fn agent_spec() -> InterfaceSpec {
    InterfaceSpec::new(AGENT_IFACE)
        .method("Release", "", "")
        .method("AuthorizePush", "o", "s")
        .method("Cancel", "", "")
}
