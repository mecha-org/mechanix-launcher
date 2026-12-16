//! The interface on the bus.
//!
//! `AddNotification(s app_id, s id, a{sv} notification)` posts the card
//! under `(app_id, id)`, and `RemoveNotification(s app_id, s id)`
//! withdraws it; both are answered at once. A notification from an empty
//! `app_id`, or from an app that is not installed, is refused with
//! `InvalidArgs`: no card is shown. Only xdg-desktop-portal, the owner of
//! `org.freedesktop.portal.Desktop`, may call: it has checked the app ID,
//! so any other caller could post as any app, and gets `AccessDenied`.
//!
//! A button pressed on a card goes to its app: an `app.` action is
//! activated on the app itself, through
//! `org.freedesktop.Application.ActivateAction` on its bus name (which
//! starts an app that can be started on D-Bus), as such an app may not
//! listen for `ActionInvoked`. Any other action is emitted as
//! `ActionInvoked(s app_id, s id, s action, av parameter)`, and the app is
//! asked to `Activate`. The parameter holds the button's target if it has
//! one. The compositor's activation token, when one came, lets the app's
//! window take the focus: it is in the platform data of `ActivateAction`
//! and `Activate` (as `activation-token` and `desktop-startup-id`), and
//! the next item of `ActionInvoked`'s parameter is `{activation-token}`.
//!
//! A reply sent from a card's field is its reply button's action with the
//! text added: after the target in `ActivateAction`'s parameter, and as the
//! last item of `ActionInvoked`'s, after the platform data (empty when no
//! token came). The app is not asked to `Activate` for a reply: inline,
//! it stays where it is.
//!
//! `SupportedOptions` has `button-purpose`: `im.reply-with-text`. No
//! `category`, other purpose or `sound` is understood yet (see `parse`).

use std::collections::HashMap;

use mecha_wayland::prelude::*;
use notifications::post::{PortalActionInvoked, WithdrawNotification};

use super::{parse, sender};
use crate::{ACCESS_DENIED, FRONTEND, PORTAL_PATH};

const IFACE: &str = "org.freedesktop.impl.portal.Notification";
/// The interface version implemented: 2 has `markup-body`, icons by file
/// descriptor, `display-hint` and the rest.
const VERSION: u32 = 2;

const INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";

/// What an app exports on its bus name to be activated.
const APPLICATION: &str = "org.freedesktop.Application";

type Notification = HashMap<String, Value>;

struct Backend {
    bus: BusId,
    export: Option<ExportId>,
    /// Follows who owns [`FRONTEND`].
    watch: Option<OwnerWatch>,
    /// Its owner now, the only caller taken.
    frontend: Option<BusName>,
}
impl Resource for Backend {}

/// Export the interface on `bus`; false if that failed.
pub(super) fn install(app: &mut App, bus: BusId) -> bool {
    if app.has_resource::<Backend>() {
        return app.resource::<Backend>().export.is_some();
    }
    let (export, watch) = {
        let mut dbus = app.resource_mut::<DBus>();
        match dbus.bus(bus) {
            Some(mut b) => {
                let spec = InterfaceSpec::new(IFACE)
                    .method("AddNotification", "ssa{sv}", "")
                    .method("RemoveNotification", "ss", "")
                    .signal("ActionInvoked", "sssav")
                    .property(
                        "SupportedOptions",
                        "a{sv}",
                        Access::Read,
                        Value::from_typed(&supported_options()),
                    )
                    .property("version", "u", Access::Read, Value::U32(VERSION));
                let export = b
                    .export(PORTAL_PATH, spec)
                    .inspect_err(|e| tracing::error!("portal: exporting Notification: {e:?}"))
                    .ok();
                let watch = export.is_some().then(|| b.watch_owner(FRONTEND));
                (export, watch)
            }
            None => {
                tracing::error!("portal: the session bus is not connected, no notifications");
                (None, None)
            }
        }
    };
    let exported = export.is_some();
    app.insert_resource(Backend {
        bus,
        export,
        watch,
        frontend: None,
    });
    app.system(on_call);
    app.system(on_owner);
    app.system(on_action_invoked);
    exported
}

/// xdg-desktop-portal started, moved or stopped.
fn on_owner(app: &mut App, e: &OwnerChanged) {
    let mut backend = app.resource_mut::<Backend>();
    if backend.watch == Some(e.watch) {
        backend.frontend = e.owner.clone();
    }
}

fn on_call(app: &mut App, e: &MethodCallReceived) {
    let frontend = {
        let backend = app.resource::<Backend>();
        if backend.export != Some(e.export) {
            return;
        }
        backend.frontend.clone()
    };
    let member = e.call.member().as_str();
    if !matches!(member, "AddNotification" | "RemoveNotification") {
        return;
    }
    if frontend.is_none() || e.call.sender() != frontend.as_ref() {
        tracing::warn!(
            "portal: refused {} from {:?}: not xdg-desktop-portal",
            e.call.member(),
            e.call.sender()
        );
        app.resource_mut::<DBus>().reply_error(
            &e.call,
            ACCESS_DENIED,
            "Only xdg-desktop-portal may call the backend",
        );
        return;
    }
    match e.call.member().as_str() {
        "AddNotification" => add(app, &e.call),
        "RemoveNotification" => remove(app, &e.call),
        _ => {}
    }
}

fn add(app: &mut App, call: &IncomingCall) {
    let Ok((app_id, id, notification)) = call.args::<(String, String, Notification)>() else {
        tracing::error!("portal: AddNotification: bad arguments");
        app.resource_mut::<DBus>()
            .reply_error(call, INVALID_ARGS, "Bad arguments");
        return;
    };
    let mut keys: Vec<&str> = notification.keys().map(String::as_str).collect();
    keys.sort_unstable();
    tracing::info!("portal: AddNotification app_id={app_id:?} id={id:?} keys={keys:?}");
    let Some(sender) = sender::find(app, &app_id) else {
        tracing::warn!("portal: AddNotification: no installed app {app_id:?}, refused");
        app.resource_mut::<DBus>()
            .reply_error(call, INVALID_ARGS, "Unknown app");
        return;
    };
    let post = {
        let installed = app.resource::<sender::Installed>();
        parse::notification(&sender, app_id, id, &notification, &installed.icon_dirs)
    };
    app.signal(post);
    app.resource_mut::<DBus>().reply(call, &());
}

fn remove(app: &mut App, call: &IncomingCall) {
    let Ok((app_id, id)) = call.args::<(String, String)>() else {
        tracing::error!("portal: RemoveNotification: bad arguments");
        app.resource_mut::<DBus>()
            .reply_error(call, INVALID_ARGS, "Bad arguments");
        return;
    };
    tracing::info!("portal: RemoveNotification app_id={app_id:?} id={id:?}");
    app.signal(WithdrawNotification { app_id, id });
    app.resource_mut::<DBus>().reply(call, &());
}

/// A portal card's action, from a button, a tap or a reply: pass it to
/// the app.
fn on_action_invoked(app: &mut App, e: &PortalActionInvoked) {
    let (bus, exported) = {
        let backend = app.resource::<Backend>();
        (backend.bus, backend.export.is_some())
    };
    if !exported {
        return;
    }
    tracing::info!(
        "portal: ActionInvoked app_id={:?} id={:?} action={:?}",
        e.app_id,
        e.id,
        e.action
    );
    let parameter: Vec<Value> = e.target.iter().cloned().collect();
    let token = e.activation_token.as_deref();
    let response = e.response.as_deref();
    let platform_data = platform_data(token);
    let application = application(&e.app_id);
    if application.is_none() {
        tracing::warn!(
            "portal: {:?} is no bus name, its app is not activated",
            e.app_id
        );
    }
    let mut dbus = app.resource_mut::<DBus>();
    if let (Some(name), Some((dest, path))) = (e.action.strip_prefix("app."), &application) {
        let mut parameter = parameter;
        parameter.extend(response.map(|text| Value::Str(text.to_owned())));
        if let Some(b) = dbus.bus(bus) {
            b.object(dest.clone(), path.clone()).call_no_reply(
                APPLICATION,
                "ActivateAction",
                &(name, parameter, platform_data),
            );
        }
        return;
    }
    if let (Some((dest, path)), Some(b), None) = (&application, dbus.bus(bus), response) {
        b.object(dest.clone(), path.clone()).call_no_reply(
            APPLICATION,
            "Activate",
            &(platform_data,),
        );
    }
    if let Some(mut b) = dbus.bus(bus) {
        b.emit_signal(
            PORTAL_PATH,
            IFACE,
            "ActionInvoked",
            &(
                &e.app_id,
                &e.id,
                &e.action,
                signal_parameter(parameter, token, response),
            ),
        );
    }
}

/// The platform data `org.freedesktop.Application` is called with: the
/// activation token, under both names apps read it by.
fn platform_data(token: Option<&str>) -> HashMap<String, Value> {
    token
        .into_iter()
        .flat_map(|token| {
            ["activation-token", "desktop-startup-id"]
                .map(|key| (key.to_owned(), Value::Str(token.to_owned())))
        })
        .collect()
}

/// `ActionInvoked`'s parameter: the target, if any, then the platform data
/// with the activation token, if one came or a reply follows, then the
/// reply's text.
fn signal_parameter(
    mut parameter: Vec<Value>,
    token: Option<&str>,
    response: Option<&str>,
) -> Vec<Value> {
    if token.is_some() || response.is_some() {
        let data: HashMap<String, Value> = token
            .map(|token| ("activation-token".to_owned(), Value::Str(token.to_owned())))
            .into_iter()
            .collect();
        parameter.push(Value::from_typed(&data));
    }
    parameter.extend(response.map(|text| Value::Str(text.to_owned())));
    parameter
}

/// `SupportedOptions`: the button purpose that opens a field to reply in.
fn supported_options() -> Notification {
    Notification::from([(
        "button-purpose".to_owned(),
        Value::from_typed(&vec![parse::REPLY_WITH_TEXT.to_owned()]),
    )])
}

/// The bus name and object path `org.freedesktop.Application` is found at
/// for `app_id`: the ID itself, and `/` + the ID with `.` as `/` and `-`
/// as `_`. `None` if either is not valid on the bus.
fn application(app_id: &str) -> Option<(BusName, ObjectPath)> {
    let path = format!("/{}", app_id.replace('.', "/").replace('-', "_"));
    Some((BusName::new(app_id).ok()?, ObjectPath::new(&path).ok()?))
}

#[cfg(test)]
mod tests;
