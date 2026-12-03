//! The D-Bus names the agent uses: NetworkManager's, the interface it
//! calls and where, and the errors the agent answers with.

use mecha_wayland::prelude::*;

/// NetworkManager's well-known name.
pub(crate) const NM: &str = "org.freedesktop.NetworkManager";

/// Where NetworkManager calls the agent: fixed, not sent at registration.
pub(crate) const AGENT_PATH: &str = "/org/freedesktop/NetworkManager/SecretAgent";
pub(crate) const AGENT_IFACE: &str = "org.freedesktop.NetworkManager.SecretAgent";

/// The agent has no secret to give: NetworkManager may ask another agent.
pub(crate) const NO_SECRETS: &str = "org.freedesktop.NetworkManager.SecretAgent.NoSecrets";
/// The user cancelled the dialog: NetworkManager stops asking.
pub(crate) const USER_CANCELED: &str = "org.freedesktop.NetworkManager.SecretAgent.UserCanceled";
/// NetworkManager cancelled the request (`CancelGetSecrets`).
pub(crate) const AGENT_CANCELED: &str = "org.freedesktop.NetworkManager.SecretAgent.AgentCanceled";
/// The caller is not the NetworkManager registered with.
pub(crate) const PERMISSION_DENIED: &str =
    "org.freedesktop.NetworkManager.SecretAgent.PermissionDenied";
/// The call's arguments did not decode.
pub(crate) const FAILED: &str = "org.freedesktop.NetworkManager.SecretAgent.Failed";

/// `org.freedesktop.NetworkManager.SecretAgent`, as NetworkManager calls it.
pub(crate) fn agent_spec() -> InterfaceSpec {
    InterfaceSpec::new(AGENT_IFACE)
        .method("GetSecrets", "a{sa{sv}}osasu", "a{sa{sv}}")
        .method("CancelGetSecrets", "os", "")
        .method("SaveSecrets", "a{sa{sv}}o", "")
        .method("DeleteSecrets", "a{sa{sv}}o", "")
}
