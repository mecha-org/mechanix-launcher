//! The `org.bluez.obex.Agent1` object that obexd calls to accept pushed
//! files.
//!
//! - Only the registered obexd may call.
//! - One push at a time waits for an answer; another one arriving
//!   meanwhile gets `Canceled`.
//! - A push is first read (its `Transfer1` name and size, and its
//!   session's device address), then shown; a file that can't be read is
//!   rejected unshown. The device shows by its address until bluetoothd
//!   names it.
//! - Accepting a push accepts the later ones of its session too, unshown:
//!   several files sent together come as one session, a push each. The
//!   device connecting again is a new session, and asks again.
//! - Accepted, the reply is the path obexd writes the file to, and the
//!   file is followed until it has arrived (`received`).
//! - The bus going away ends the agent for good: the D-Bus module does
//!   not reconnect, so receiving needs the launcher restarted.

use mecha_wayland::dbus::DecodeError;
use mecha_wayland::prelude::*;

use super::interface::{ACCESS_DENIED, AGENT_PATH, CANCELED, REJECTED, agent_spec};
use super::{device, received, transfer};
use crate::signals::{
    DeviceInfo, FileInfo, PushAnswer, PushCancelled, PushDevice, PushRequested, Reply, Request,
    Share,
};

/// A push whose call is not answered yet.
struct PendingCall {
    id: u64,
    call: IncomingCall,
    transfer: ObjectPath,
    /// Its `Session1` object, once the transfer is read.
    session: Option<ObjectPath>,
    /// `None` while the transfer is read; then shown.
    file: Option<FileInfo>,
    /// The device sending, once shown; `None` if obexd did not say.
    device: Option<DeviceInfo>,
}

pub(crate) struct Agent {
    bus: BusId,
    export: Option<ExportId>,
    /// The only caller accepted; set by `register`.
    obexd: Option<BusName>,
    next_id: u64,
    active: Option<PendingCall>,
    /// The session last accepted: its next pushes are not asked about.
    accepted: Option<(ObjectPath, Share)>,
}
impl Resource for Agent {}

/// Export the agent on `bus`, and look sending devices up on `devices`
/// (where bluetoothd is); false if exporting failed.
pub(crate) fn install(app: &mut App, bus: BusId, devices: BusId) -> bool {
    if app.has_resource::<Agent>() {
        return app.resource::<Agent>().export.is_some();
    }
    let export = {
        let mut dbus = app.resource_mut::<DBus>();
        match dbus.bus(bus) {
            Some(mut b) => b
                .export(AGENT_PATH, agent_spec())
                .inspect_err(|e| tracing::error!("obex: exporting the agent: {e:?}"))
                .ok(),
            None => {
                tracing::error!("obex: the bus is not connected, no OBEX agent");
                None
            }
        }
    };
    let exported = export.is_some();
    app.insert_resource(Agent {
        bus,
        export,
        obexd: None,
        next_id: 1,
        active: None,
        accepted: None,
    });
    app.system(on_call).system(on_answer).system(on_disconnect);
    transfer::install(app, bus);
    received::install(app, bus);
    device::install(app, devices);
    exported
}

fn on_call(app: &mut App, e: &MethodCallReceived) {
    let obexd = {
        let agent = app.resource::<Agent>();
        if agent.export != Some(e.export) {
            return;
        }
        agent.obexd.clone()
    };
    if obexd.is_none() || e.call.sender() != obexd.as_ref() {
        tracing::warn!(
            "obex: refused {} from {:?}: not obexd",
            e.call.member(),
            e.call.sender()
        );
        app.resource_mut::<DBus>()
            .reply_error(&e.call, ACCESS_DENIED, "Only obexd may call the agent");
        return;
    }
    let call = &e.call;
    match decode(call) {
        Ok(Some(AgentCall::Release)) => release(app, call),
        Ok(Some(AgentCall::Cancel)) => cancel(app, call),
        Ok(Some(AgentCall::AuthorizePush(path))) => authorize_push(app, call, path),
        Ok(None) => {}
        Err(error) => {
            tracing::error!("obex: {}: bad arguments: {error:?}", call.member());
            app.resource_mut::<DBus>()
                .reply_error(call, REJECTED, "Bad arguments");
        }
    }
}

/// What obexd asked for.
enum AgentCall {
    Release,
    Cancel,
    AuthorizePush(ObjectPath),
}

/// The call's member and arguments; `None` for a member not exported.
fn decode(call: &IncomingCall) -> Result<Option<AgentCall>, DecodeError> {
    Ok(match call.member().as_str() {
        "Release" => Some(AgentCall::Release),
        "Cancel" => Some(AgentCall::Cancel),
        "AuthorizePush" => {
            let (path,) = call.args::<(ObjectPath,)>()?;
            Some(AgentCall::AuthorizePush(path))
        }
        _ => None,
    })
}

/// Refused while another push waits; otherwise kept and read.
fn authorize_push(app: &mut App, call: &IncomingCall, transfer: ObjectPath) {
    if app.resource::<Agent>().active.is_some() {
        tracing::warn!("obex: refused the push {transfer}: another is open");
        app.resource_mut::<DBus>()
            .reply_error(call, CANCELED, "Another request is open");
        return;
    }
    tracing::info!("obex: AuthorizePush for {transfer}");
    let id = {
        let mut agent = app.resource_mut::<Agent>();
        let id = agent.next_id;
        agent.next_id += 1;
        agent.active = Some(PendingCall {
            id,
            call: call.clone(),
            transfer: transfer.clone(),
            session: None,
            file: None,
            device: None,
        });
        id
    };
    transfer::read(app, id, &transfer);
}

/// Push `id` is of `session`: accept it at once, as true, if the user
/// accepted that session already; otherwise it is still to be shown.
pub(crate) fn accept_in_session(
    app: &mut App,
    id: u64,
    session: &ObjectPath,
    file: &FileInfo,
) -> bool {
    let (pending, share) = {
        let mut agent = app.resource_mut::<Agent>();
        let share = agent
            .accepted
            .as_ref()
            .filter(|(accepted, _)| accepted == session)
            .map(|(_, share)| share.clone());
        let Some(pending) = agent.active.as_mut().filter(|p| p.id == id) else {
            return false;
        };
        pending.session = Some(session.clone());
        let Some(share) = share else {
            return false;
        };
        (agent.active.take(), share)
    };
    if let Some(PendingCall { call, transfer, .. }) = pending {
        tracing::info!("obex: {transfer} accepted with its session");
        accept(app, id, share, &call, &transfer, &file.name);
    }
    true
}

/// Answer push `id` with where obexd is to write its file.
fn accept(
    app: &mut App,
    id: u64,
    share: Share,
    call: &IncomingCall,
    transfer: &ObjectPath,
    name: &str,
) {
    let path = received::start(app, id, share, transfer, name);
    app.resource_mut::<DBus>()
        .reply(call, &(path.to_string_lossy().as_ref(),));
}

/// Push `id`'s transfer was read: show it, and look its device up by
/// `address`; or reject it unread.
pub(crate) fn file_read(
    app: &mut App,
    id: u64,
    file: Option<FileInfo>,
    address: Option<String>,
) {
    let reading = app
        .resource::<Agent>()
        .active
        .as_ref()
        .is_some_and(|p| p.id == id && p.file.is_none());
    if !reading {
        return;
    }
    let Some(file) = file else {
        if let Some(pending) = app.resource_mut::<Agent>().active.take() {
            tracing::warn!("obex: {} could not be read, rejected", pending.transfer);
            app.resource_mut::<DBus>()
                .reply_error(&pending.call, REJECTED, "The file could not be read");
        }
        return;
    };
    let request = {
        let mut agent = app.resource_mut::<Agent>();
        let Some(pending) = agent.active.as_mut() else {
            return;
        };
        pending.file = Some(file.clone());
        pending.device = address.clone().map(device::from_address);
        Request {
            id,
            transfer: pending.transfer.clone(),
            file,
            device: pending.device.clone(),
        }
    };
    app.signal(PushRequested(request));
    if let Some(address) = address {
        device::read(app, id, &address);
    }
}

/// Apply `change` to push `id`'s device and tell the dialog, if the push
/// is still shown.
pub(crate) fn update_device(
    app: &mut App,
    id: u64,
    change: impl FnOnce(DeviceInfo) -> DeviceInfo,
) {
    let device = {
        let mut agent = app.resource_mut::<Agent>();
        let Some(device) = agent
            .active
            .as_mut()
            .filter(|p| p.id == id && p.file.is_some())
            .and_then(|p| p.device.as_mut())
        else {
            return;
        };
        *device = change(device.clone());
        device.clone()
    };
    app.signal(PushDevice { id, device });
}

fn on_answer(app: &mut App, e: &PushAnswer) {
    let pending = {
        let mut agent = app.resource_mut::<Agent>();
        agent
            .active
            .take_if(|p| p.id == e.id && p.file.is_some())
    };
    let Some(PendingCall {
        call,
        transfer,
        session,
        file: Some(file),
        device,
        ..
    }) = pending
    else {
        return;
    };
    match e.reply {
        Reply::Accept => {
            tracing::info!("obex: {transfer} accepted");
            let share = Share {
                id: e.id,
                device: device.map(|d| d.name),
            };
            app.resource_mut::<Agent>().accepted = session.map(|s| (s, share.clone()));
            accept(app, e.id, share, &call, &transfer, &file.name);
        }
        Reply::Reject => {
            tracing::info!("obex: {transfer} rejected");
            app.resource_mut::<DBus>()
                .reply_error(&call, REJECTED, "Rejected by the user");
        }
    }
}

fn cancel(app: &mut App, call: &IncomingCall) {
    app.resource_mut::<DBus>().reply(call, &());
    tracing::info!("obex: obexd cancelled");
    cancel_active(app);
}

/// obexd unregistered the agent: drop everything until re-registered.
fn release(app: &mut App, call: &IncomingCall) {
    app.resource_mut::<DBus>().reply(call, &());
    tracing::info!("obex: the agent was released");
    {
        let mut agent = app.resource_mut::<Agent>();
        agent.obexd = None;
        agent.accepted = None;
    }
    cancel_active(app);
}

/// Answer the open push `Canceled`, and close it if shown.
fn cancel_active(app: &mut App) {
    let Some(pending) = app.resource_mut::<Agent>().active.take() else {
        return;
    };
    app.resource_mut::<DBus>()
        .reply_error(&pending.call, CANCELED, "Canceled");
    if pending.file.is_some() {
        app.signal(PushCancelled { id: pending.id });
    }
}

/// Accept calls only from `obexd`; a change drops the open push.
pub(crate) fn set_obexd(app: &mut App, obexd: Option<BusName>) {
    {
        let mut agent = app.resource_mut::<Agent>();
        if agent.obexd == obexd {
            return;
        }
        agent.obexd = obexd;
        // Another obexd numbers its sessions afresh.
        agent.accepted = None;
    }
    cancel_active(app);
}

/// The obexd registered with, if any.
pub(crate) fn obexd(app: &App) -> Option<BusName> {
    app.resource::<Agent>().obexd.clone()
}

/// The bus is gone, for good: drop everything and close the dialog.
fn on_disconnect(app: &mut App, e: &BusDisconnected) {
    let pending = {
        let mut agent = app.resource_mut::<Agent>();
        if e.bus != agent.bus {
            return;
        }
        tracing::error!("obex: the bus went away, no OBEX agent until the launcher restarts");
        // Its export went with the bus, and there is no reconnecting.
        agent.export = None;
        agent.obexd = None;
        agent.accepted = None;
        agent.active.take()
    };
    if let Some(PendingCall {
        id, file: Some(_), ..
    }) = pending
    {
        app.signal(PushCancelled { id });
    }
}

#[cfg(test)]
mod tests;
