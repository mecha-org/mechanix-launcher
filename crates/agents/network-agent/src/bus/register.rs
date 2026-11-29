//! Registers the agent with NetworkManager.
//!
//! `AgentManager.Register` makes the launcher a secret agent for this
//! session. NetworkManager then calls `/org/freedesktop/NetworkManager/SecretAgent`
//! on the launcher's connection; the path is fixed, so it is not sent.
//! A failed registration is logged and the launcher runs without an
//! agent. NetworkManager drops the registration when the launcher leaves
//! the bus. The agent takes calls only from the NetworkManager that
//! answered ([`network_manager`]), and registers again whenever
//! NetworkManager (re)appears.
//!
//! A call in flight when NetworkManager leaves went to the one leaving:
//! it is forgotten once a new NetworkManager appears, and sent again. The
//! bus going away ends registration for good: there is no reconnecting.

use mecha_wayland::prelude::*;

use super::interface::NM;

const MANAGER_PATH: &str = "/org/freedesktop/NetworkManager/AgentManager";
const AGENT_MANAGER: &str = "org.freedesktop.NetworkManager.AgentManager";

/// Who the agent is to NetworkManager: one registration per identifier
/// and user.
pub(crate) const IDENTIFIER: &str = "org.mechanix.launcher";

const DAEMON: &str = "org.freedesktop.DBus";

#[derive(Debug)]
struct Registration {
    bus: BusId,
    /// `Register` in flight.
    call: Option<CallId>,
    /// NetworkManager left since `call` was sent: its answer, if any, is
    /// from the one that left.
    call_stale: bool,
    owner_changed: Option<MatchId>,
    /// The NetworkManager registered with: the only caller accepted.
    network_manager: Option<BusName>,
}
impl Resource for Registration {}

/// Register the agent with NetworkManager on `bus`.
pub(crate) fn install(app: &mut App, bus: BusId) {
    if app.has_resource::<Registration>() {
        return;
    }
    let owner_changed = app.resource_mut::<DBus>().bus(bus).map(|mut b| {
        b.add_match(
            MatchRule::signal()
                .sender(DAEMON)
                .interface(DAEMON)
                .member("NameOwnerChanged")
                .arg(0, NM),
        )
    });
    app.insert_resource(Registration {
        bus,
        call: None,
        call_stale: false,
        owner_changed,
        network_manager: None,
    });
    app.system(on_reply)
        .system(on_owner_changed)
        .system(on_disconnect);
    register(app);
}

/// The NetworkManager registered with, if any.
pub(crate) fn network_manager(app: &App) -> Option<BusName> {
    app.resource::<Registration>().network_manager.clone()
}

fn register(app: &mut App) {
    let bus = app.resource::<Registration>().bus;
    tracing::info!("network: registering the secret agent as {IDENTIFIER}");
    let id = {
        let mut dbus = app.resource_mut::<DBus>();
        let Some(mut b) = dbus.bus(bus) else {
            tracing::error!("network: Register: the bus is not connected");
            return;
        };
        b.send(MethodCall::new(NM, MANAGER_PATH, AGENT_MANAGER, "Register").body(&(IDENTIFIER,)))
    };
    let mut reg = app.resource_mut::<Registration>();
    reg.call = Some(id);
    reg.call_stale = false;
}

fn on_reply(app: &mut App, e: &MethodReply) {
    let mut reg = app.resource_mut::<Registration>();
    if reg.call != Some(e.call) {
        return;
    }
    reg.call = None;
    let msg = match &e.result {
        Ok(msg) => msg,
        Err(error) => {
            tracing::error!("network: Register failed, no secret agent: {error:?}");
            return;
        }
    };
    let Some(network_manager) = msg.sender().cloned() else {
        tracing::error!("network: the registration's reply has no sender");
        return;
    };
    tracing::info!("network: secret agent registered with {network_manager}");
    reg.network_manager = Some(network_manager);
}

/// NetworkManager went away or came back: forget it, or register again.
fn on_owner_changed(app: &mut App, e: &SignalReceived) {
    let mut reg = app.resource_mut::<Registration>();
    if e.bus != reg.bus || reg.owner_changed.is_none_or(|m| !e.matches.contains(&m)) {
        return;
    }
    let Ok((_, old_owner, new_owner)) = e.msg.body::<(String, String, String)>() else {
        return;
    };
    let left = reg
        .network_manager
        .as_ref()
        .is_some_and(|nm| nm.as_str() != new_owner);
    if left {
        tracing::warn!("network: NetworkManager went away");
        reg.network_manager = None;
    }
    if !old_owner.is_empty() && reg.call.is_some() {
        reg.call_stale = true;
    }
    // One sent before NetworkManager first appeared reaches it (it was
    // started for that call); one sent to a NetworkManager that left
    // does not.
    let in_flight = reg.call.is_some() && !reg.call_stale;
    let again = reg.network_manager.is_none() && !in_flight && !new_owner.is_empty();
    drop(reg);
    if left {
        app.signal(NetworkManagerLeft);
    }
    if again {
        // Replaces a stale call: its answer, when it comes, is ignored.
        register(app);
    }
}

/// The bus is gone, and with it the registration and its match.
fn on_disconnect(app: &mut App, e: &BusDisconnected) {
    let left = {
        let mut reg = app.resource_mut::<Registration>();
        if e.bus != reg.bus {
            return;
        }
        reg.call = None;
        reg.call_stale = false;
        reg.owner_changed = None;
        reg.network_manager.take().is_some()
    };
    if left {
        app.signal(NetworkManagerLeft);
    }
}

/// The NetworkManager registered with is gone (it left, or the bus did):
/// nothing it asked for can be answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NetworkManagerLeft;
impl Signal for NetworkManagerLeft {}

#[cfg(test)]
mod tests;
