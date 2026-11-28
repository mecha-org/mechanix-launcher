//! The `org.freedesktop.NetworkManager.SecretAgent` object that
//! NetworkManager calls for secrets it does not have.
//!
//! - Only the NetworkManager registered with may call. Secrets are never
//!   logged: only the connection's name, SSID and key management are.
//! - For now no secret is ever given: `GetSecrets` is read into the
//!   request a dialog would show (see [`connection::request`]), logged,
//!   and answered `NoSecrets`; NetworkManager asks its other agents, if
//!   any.
//! - NetworkManager stores the secrets, so `SaveSecrets` and
//!   `DeleteSecrets` have nothing to do.

use mecha_wayland::dbus::DecodeError;
use mecha_wayland::prelude::*;

use super::connection::{self, Refusal, Settings, id, key_mgmt};
use super::interface::{AGENT_PATH, FAILED, NO_SECRETS, PERMISSION_DENIED, agent_spec};
use super::register;

pub(crate) struct Agent {
    export: Option<ExportId>,
}
impl Resource for Agent {}

/// Export the agent on `bus`; false if that failed.
pub(crate) fn install(app: &mut App, bus: BusId) -> bool {
    if app.has_resource::<Agent>() {
        return app.resource::<Agent>().export.is_some();
    }
    let export = {
        let mut dbus = app.resource_mut::<DBus>();
        match dbus.bus(bus) {
            Some(mut b) => b
                .export(AGENT_PATH, agent_spec())
                .inspect_err(|e| tracing::error!("network: exporting the agent: {e:?}"))
                .ok(),
            None => {
                tracing::error!("network: the bus is not connected, no secret agent");
                None
            }
        }
    };
    let exported = export.is_some();
    app.insert_resource(Agent { export });
    app.system(on_call);
    exported
}

fn on_call(app: &mut App, e: &MethodCallReceived) {
    if app.resource::<Agent>().export != Some(e.export) {
        return;
    }
    let call = &e.call;
    let network_manager = register::network_manager(app);
    if network_manager.is_none() || call.sender() != network_manager.as_ref() {
        tracing::warn!(
            "network: refused {} from {:?}: not NetworkManager",
            call.member(),
            call.sender()
        );
        app.resource_mut::<DBus>().reply_error(
            call,
            PERMISSION_DENIED,
            "Only NetworkManager may call the agent",
        );
        return;
    }
    match decode(call) {
        Ok(Some(AgentCall::GetSecrets {
            connection,
            setting,
            flags,
        })) => get_secrets(app, call, &connection, &setting, flags),
        Ok(Some(AgentCall::CancelGetSecrets { path, setting })) => {
            tracing::info!("network: CancelGetSecrets for {path}: {setting}");
            app.resource_mut::<DBus>().reply(call, &());
        }
        Ok(Some(AgentCall::Store)) => app.resource_mut::<DBus>().reply(call, &()),
        Ok(None) => {}
        Err(error) => {
            tracing::error!("network: {}: bad arguments: {error:?}", call.member());
            app.resource_mut::<DBus>()
                .reply_error(call, FAILED, "Bad arguments");
        }
    }
}

/// Read what to ask the user. No dialog yet: always `NoSecrets`.
fn get_secrets(
    app: &mut App,
    call: &IncomingCall,
    connection: &Settings,
    setting: &str,
    flags: u32,
) {
    let name = id(connection);
    match connection::request(connection, setting, flags) {
        Ok(request) => tracing::info!(
            "network: {name:?} needs the {:?} password of {:?}{}; no dialog yet",
            request.kind,
            request.ssid,
            if request.retry { " again" } else { "" },
        ),
        Err(Refusal::NoInteraction) => {
            tracing::info!("network: {name:?} needs {setting}, but the user may not be asked")
        }
        Err(Refusal::Unsupported) => tracing::warn!(
            "network: {name:?} needs {setting} (key-mgmt {:?}): not supported",
            key_mgmt(connection),
        ),
    }
    app.resource_mut::<DBus>()
        .reply_error(call, NO_SECRETS, "No secrets");
}

/// What NetworkManager asked for.
enum AgentCall {
    GetSecrets {
        connection: Settings,
        setting: String,
        flags: u32,
    },
    CancelGetSecrets {
        path: ObjectPath,
        setting: String,
    },
    /// `SaveSecrets` or `DeleteSecrets`: NetworkManager stores them.
    Store,
}

/// The call's member and arguments; `None` for a member not exported.
fn decode(call: &IncomingCall) -> Result<Option<AgentCall>, DecodeError> {
    Ok(match call.member().as_str() {
        "GetSecrets" => {
            let (connection, _path, setting, _hints, flags): (
                Settings,
                ObjectPath,
                String,
                Vec<String>,
                u32,
            ) = call.args()?;
            Some(AgentCall::GetSecrets {
                connection,
                setting,
                flags,
            })
        }
        "CancelGetSecrets" => {
            let (path, setting) = call.args()?;
            Some(AgentCall::CancelGetSecrets { path, setting })
        }
        "SaveSecrets" | "DeleteSecrets" => {
            call.args::<(Settings, ObjectPath)>()?;
            Some(AgentCall::Store)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests;
