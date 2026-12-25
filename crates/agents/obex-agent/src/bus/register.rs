//! Registers the agent with obexd.
//!
//! obexd takes one agent, for every push. A failed registration is
//! logged and the launcher runs without one; obexd not installed or not
//! running is the usual case, and its name appearing later registers
//! then. obexd drops the registration when the launcher leaves the bus.
//! The agent takes calls only from the obexd that answered, and
//! registers again whenever obexd (re)appears. Which obexd that is lives
//! in the agent alone ([`agent::obexd`]).
//!
//! A call in flight when obexd leaves went to the one leaving: it is
//! forgotten once a new obexd appears, and sent again. The bus going
//! away ends registration for good: there is no reconnecting.

use mecha_wayland::prelude::*;

use super::{agent, received};
use super::interface::{AGENT_PATH, OBEX};

const MANAGER_PATH: &str = "/org/bluez/obex";
const AGENT_MANAGER: &str = "org.bluez.obex.AgentManager1";

/// obexd is not installed, or could not be started.
const SERVICE_UNKNOWN: &str = "org.freedesktop.DBus.Error.ServiceUnknown";

#[derive(Debug)]
struct Registration {
    bus: BusId,
    /// `RegisterAgent` in flight.
    call: Option<CallId>,
    /// obexd left since `call` was sent: its answer, if any, is from the
    /// one that left.
    call_stale: bool,
    /// Who owns obexd's name, as last told; `None` while it is not running.
    owner: Option<BusName>,
    watch: Option<OwnerWatch>,
}
impl Resource for Registration {}

/// Register the agent exported on `bus`.
pub(crate) fn install(app: &mut App, bus: BusId) {
    if app.has_resource::<Registration>() {
        return;
    }
    let watch = app
        .resource_mut::<DBus>()
        .bus(bus)
        .map(|mut b| b.watch_owner(OBEX));
    app.insert_resource(Registration {
        bus,
        call: None,
        call_stale: false,
        owner: None,
        watch,
    });
    app.system(on_reply).system(on_owner).system(on_disconnect);
    // Sent at once, not on an owner: this call is what starts obexd.
    register(app);
}

fn register(app: &mut App) {
    let bus = app.resource::<Registration>().bus;
    tracing::info!("obex: registering the agent");
    let id = {
        let mut dbus = app.resource_mut::<DBus>();
        let Some(mut b) = dbus.bus(bus) else {
            tracing::error!("obex: RegisterAgent: the bus is not connected");
            return;
        };
        b.send(
            MethodCall::new(OBEX, MANAGER_PATH, AGENT_MANAGER, "RegisterAgent")
                .body(&(ObjectPath::from(AGENT_PATH),)),
        )
    };
    let mut reg = app.resource_mut::<Registration>();
    reg.call = Some(id);
    reg.call_stale = false;
}

fn on_reply(app: &mut App, e: &MethodReply) {
    {
        let mut reg = app.resource_mut::<Registration>();
        if reg.call != Some(e.call) {
            return;
        }
        reg.call = None;
    }
    let msg = match &e.result {
        Ok(msg) => msg,
        Err(error) if error.is(SERVICE_UNKNOWN) => {
            tracing::info!("obex: obexd is not available, no OBEX agent until it starts");
            return;
        }
        Err(error) => {
            tracing::error!("obex: RegisterAgent failed, no OBEX agent: {error:?}");
            return;
        }
    };
    let Some(obexd) = msg.sender().cloned() else {
        tracing::error!("obex: the registration's reply has no sender");
        return;
    };
    tracing::info!("obex: agent registered with {obexd}");
    agent::set_obexd(app, Some(obexd));
}

/// obexd went away or came back: forget it, or register again.
fn on_owner(app: &mut App, e: &OwnerChanged) {
    // `OwnerChanged` gives only the new owner: the old one is kept here.
    let left = {
        let mut reg = app.resource_mut::<Registration>();
        if reg.watch != Some(e.watch) {
            return;
        }
        let was = std::mem::replace(&mut reg.owner, e.owner.clone());
        was.is_some() && was != e.owner
    };
    if left {
        received::obexd_left(app);
    }
    let gone = agent::obexd(app).is_some_and(|o| Some(&o) != e.owner.as_ref());
    if gone {
        tracing::warn!("obex: obexd went away, its push is dropped");
        agent::set_obexd(app, None);
    }
    let in_flight = {
        let mut reg = app.resource_mut::<Registration>();
        if left && reg.call.is_some() {
            reg.call_stale = true;
        }
        // One sent before obexd first appeared reaches it (it was
        // started for that call); one sent to an obexd that left does not.
        reg.call.is_some() && !reg.call_stale
    };
    if agent::obexd(app).is_none() && !in_flight && e.owner.is_some() {
        // Replaces a stale call: its answer, when it comes, is ignored.
        register(app);
    }
}

/// The bus is gone, and with it the registration and its watch.
fn on_disconnect(app: &mut App, e: &BusDisconnected) {
    let mut reg = app.resource_mut::<Registration>();
    if e.bus == reg.bus {
        reg.call = None;
        reg.call_stale = false;
        reg.owner = None;
        reg.watch = None;
    }
}

#[cfg(test)]
mod tests;
