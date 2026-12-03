//! The `org.freedesktop.NetworkManager.SecretAgent` object that
//! NetworkManager calls for secrets it does not have.
//!
//! - Only the NetworkManager registered with may call. Secrets are never
//!   logged: only the connection's name, SSID and key management are.
//! - `GetSecrets` for a Wi-Fi password ([`connection::request`]) opens the
//!   dialog ([`SecretsRequested`]) and waits for its [`SecretsAnswer`]:
//!   the password, or `UserCanceled`. Anything else is answered
//!   `NoSecrets` at once, and NetworkManager asks its other agents, if
//!   any.
//! - One request at a time waits for the dialog; another one arriving
//!   meanwhile gets `NoSecrets`.
//! - `CancelGetSecrets` for the open request, or NetworkManager leaving,
//!   closes the dialog ([`SecretsCancelled`]).
//! - NetworkManager stores the secrets, so `SaveSecrets` and
//!   `DeleteSecrets` have nothing to do.

use mecha_wayland::dbus::DecodeError;
use mecha_wayland::prelude::*;

use super::connection::{self, Refusal, Settings, WIRELESS_SECURITY, id, key_mgmt, secret_key};
use super::interface::{
    AGENT_CANCELED, AGENT_PATH, FAILED, NO_SECRETS, PERMISSION_DENIED, USER_CANCELED, agent_spec,
};
use super::register::{self, NetworkManagerLeft};
use crate::signals::{Reply, SecretsAnswer, SecretsCancelled, SecretsRequested};

/// A `GetSecrets` waiting for the dialog's answer.
struct Pending {
    id: u64,
    call: IncomingCall,
    /// What `CancelGetSecrets` names it by.
    path: ObjectPath,
    setting: String,
    /// The [`WIRELESS_SECURITY`] key the password is answered under.
    secret: &'static str,
}

pub(crate) struct Agent {
    export: Option<ExportId>,
    next_id: u64,
    pending: Option<Pending>,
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
    app.insert_resource(Agent {
        export,
        next_id: 1,
        pending: None,
    });
    app.system(on_call).system(on_answer).system(on_left);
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
            path,
            setting,
            flags,
        })) => get_secrets(app, call, &connection, path, setting, flags),
        Ok(Some(AgentCall::CancelGetSecrets { path, setting })) => {
            cancel(app, call, &path, &setting)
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

/// Open the dialog for a Wi-Fi password; refuse anything else, or a
/// second request while one is open.
fn get_secrets(
    app: &mut App,
    call: &IncomingCall,
    connection: &Settings,
    path: ObjectPath,
    setting: String,
    flags: u32,
) {
    let name = id(connection);
    let asked = connection::request(connection, &setting, flags).and_then(|request| {
        let secret = secret_key(connection, request.kind).ok_or(Refusal::Unsupported)?;
        Ok((request, secret))
    });
    let (request, secret) = match asked {
        Ok(asked) => asked,
        Err(refusal) => {
            match refusal {
                Refusal::NoInteraction => tracing::info!(
                    "network: {name:?} needs {setting}, but the user may not be asked"
                ),
                Refusal::Unsupported => tracing::warn!(
                    "network: {name:?} needs {setting} (key-mgmt {:?}): not supported",
                    key_mgmt(connection),
                ),
            }
            app.resource_mut::<DBus>()
                .reply_error(call, NO_SECRETS, "No secrets");
            return;
        }
    };
    if app.resource::<Agent>().pending.is_some() {
        tracing::warn!("network: refused {name:?}: another request is open");
        app.resource_mut::<DBus>()
            .reply_error(call, NO_SECRETS, "Another request is open");
        return;
    }
    tracing::info!(
        "network: asking for the {:?} password of {:?}{}",
        request.kind,
        request.ssid,
        if request.retry { " again" } else { "" },
    );
    let id = {
        let mut agent = app.resource_mut::<Agent>();
        let id = agent.next_id;
        agent.next_id += 1;
        agent.pending = Some(Pending {
            id,
            call: call.clone(),
            path,
            setting,
            secret,
        });
        id
    };
    app.signal(SecretsRequested { id, request });
}

/// `CancelGetSecrets`: NetworkManager stopped waiting. The open request,
/// if it is this one, is answered `AgentCanceled` and its dialog closed.
fn cancel(app: &mut App, call: &IncomingCall, path: &ObjectPath, setting: &str) {
    app.resource_mut::<DBus>().reply(call, &());
    let cancelled = app
        .resource_mut::<Agent>()
        .pending
        .take_if(|p| &p.path == path && p.setting == setting);
    let Some(pending) = cancelled else {
        return;
    };
    tracing::info!("network: NetworkManager cancelled request {}", pending.id);
    app.resource_mut::<DBus>().reply_error(
        &pending.call,
        AGENT_CANCELED,
        "Cancelled by NetworkManager",
    );
    app.signal(SecretsCancelled { id: pending.id });
}

/// The dialog answered: send the password, or `UserCanceled`.
fn on_answer(app: &mut App, e: &SecretsAnswer) {
    let answered = app
        .resource_mut::<Agent>()
        .pending
        .take_if(|p| p.id == e.id);
    let Some(pending) = answered else {
        return;
    };
    match &e.reply {
        Reply::Password(password) => {
            // The bus needs a `String`: this copy is not wiped, and goes
            // as soon as it is sent.
            let password = String::from_utf8_lossy(password.as_bytes()).into_owned();
            let secrets = Settings::from([(
                WIRELESS_SECURITY.to_owned(),
                PropMap::from([(pending.secret.to_owned(), Value::Str(password))]),
            )]);
            tracing::info!("network: sending the password for request {}", pending.id);
            app.resource_mut::<DBus>().reply(&pending.call, &(secrets,));
        }
        Reply::Cancel => {
            tracing::info!("network: the user cancelled request {}", pending.id);
            app.resource_mut::<DBus>().reply_error(
                &pending.call,
                USER_CANCELED,
                "Cancelled by the user",
            );
        }
    }
}

/// NetworkManager is gone: nobody waits for the open request any more.
fn on_left(app: &mut App, _: &NetworkManagerLeft) {
    let Some(pending) = app.resource_mut::<Agent>().pending.take() else {
        return;
    };
    tracing::warn!("network: request {} dropped", pending.id);
    app.signal(SecretsCancelled { id: pending.id });
}

/// What NetworkManager asked for.
enum AgentCall {
    GetSecrets {
        connection: Settings,
        path: ObjectPath,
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
            let (connection, path, setting, _hints, flags): (
                Settings,
                ObjectPath,
                String,
                Vec<String>,
                u32,
            ) = call.args()?;
            Some(AgentCall::GetSecrets {
                connection,
                path,
                setting,
                flags,
            })
        }
        "CancelGetSecrets" => {
            let (path, setting) = call.args()?;
            Some(AgentCall::CancelGetSecrets { path, setting })
        }
        // TODO: store secrets the agent owns (`agent-owned` flags), such as
        // in the Secret Service, instead of leaving them all to
        // NetworkManager.
        "SaveSecrets" | "DeleteSecrets" => {
            call.args::<(Settings, ObjectPath)>()?;
            Some(AgentCall::Store)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests;
