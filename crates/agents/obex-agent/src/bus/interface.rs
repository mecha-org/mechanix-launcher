//! The D-Bus names the agent uses: where it is exported, the interface
//! obexd calls, and the errors it answers with.

use mecha_wayland::prelude::*;

pub(crate) const OBEX: &str = "org.bluez.obex";
/// Above every session and transfer of a push.
pub(crate) const SERVER_PATH: &str = "/org/bluez/obex/server";
/// A push in progress, for its name, size and session.
pub(crate) const TRANSFER_IFACE: &str = "org.bluez.obex.Transfer1";
/// A push's session, for the sending device's address.
pub(crate) const SESSION_IFACE: &str = "org.bluez.obex.Session1";

/// bluetoothd, on the system bus: where the sending device is named.
pub(crate) const BLUEZ: &str = "org.bluez";
pub(crate) const DEVICE_IFACE: &str = "org.bluez.Device1";
pub(crate) const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";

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
