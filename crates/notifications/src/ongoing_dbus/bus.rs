use mecha_wayland::dbus::{
    Body, BusName, ExportId, IncomingCall, InterfaceSpec, MethodCallReceived, ObjectPath,
    OwnerWatch, Value,
};
use mecha_wayland::prelude::*;

use super::constants::{CREATE, DISMISSED, GET_CAPABILITIES, INTERFACE, NAME, ROOT};
use super::methods::{self, OngoingMethod};
use crate::notification_store::NotificationStore;

pub struct OngoingRoot {
    pub export: ExportId,
}
impl Resource for OngoingRoot {}

pub fn register(app: &mut App) -> Option<ExportId> {
    let root = object_path_of(ROOT)?;
    let spec = InterfaceSpec::new(INTERFACE)
        .method(CREATE, "ssssa{sv}", "o")
        .method(GET_CAPABILITIES, "", "as")
        .signal(DISMISSED, "o");
    app.resource_mut::<DBus>()
        .session()
        .request_name(NAME, NameFlags::DO_NOT_QUEUE);
    export(app, root, spec)
}

pub fn on_call(app: &mut App, e: &MethodCallReceived) {
    if e.export != app.resource::<OngoingRoot>().export {
        return;
    }
    match OngoingMethod::parse(&e.call) {
        Ok(OngoingMethod::Create(args)) => methods::create(app, &e.call, args),
        Ok(OngoingMethod::GetCapabilities) => methods::capabilities(app, &e.call),
        Err(err) => {
            let (name, text) = err.reply();
            reply_error(app, &e.call, name, text);
        }
    }
}

pub fn object_path(segment: &str, notification_id: u32) -> Option<ObjectPath> {
    object_path_of(&format!("{ROOT}/{segment}/{notification_id}"))
}

fn object_path_of(path: &str) -> Option<ObjectPath> {
    match ObjectPath::new(path) {
        Ok(path) => Some(path),
        Err(err) => {
            eprintln!("ongoing: {err}");
            None
        }
    }
}

pub fn export(app: &mut App, path: ObjectPath, spec: InterfaceSpec) -> Option<ExportId> {
    let export = app.resource_mut::<DBus>().session().export(path, spec);
    match export {
        Ok(export) => Some(export),
        Err(err) => {
            eprintln!("ongoing: {err:?}");
            None
        }
    }
}

pub fn unexport(app: &mut App, export: ExportId) {
    app.resource_mut::<DBus>().session().unexport(export);
}

pub fn owner(app: &App, notification_id: u32) -> Option<BusName> {
    let store = app.resource::<NotificationStore>();
    store.get(notification_id)?.sender.clone()
}

pub fn watch_owner(app: &mut App, owner: BusName) -> OwnerWatch {
    app.resource_mut::<DBus>().session().watch_owner(owner)
}

pub fn unwatch_owner(app: &mut App, watch: OwnerWatch) {
    app.resource_mut::<DBus>().session().unwatch_owner(watch);
}

pub fn publish(app: &mut App, export: ExportId, name: &str, value: Value) {
    let stored = app
        .resource_mut::<DBus>()
        .session()
        .set_property_value(export, name, value);
    if let Err(err) = stored {
        eprintln!("ongoing: {err:?}");
    }
}

pub fn emit_to_owner<B: Body>(
    app: &mut App,
    notification_id: u32,
    path: ObjectPath,
    interface: &'static str,
    member: &'static str,
    body: &B,
) {
    let Some(owner) = owner(app, notification_id) else {
        return;
    };
    app.resource_mut::<DBus>()
        .session()
        .emit_signal_to(owner, path, interface, member, body);
}

pub fn emit_dismissed(app: &mut App, owner: BusName, object: ObjectPath) {
    let Some(root) = object_path_of(ROOT) else {
        return;
    };
    app.resource_mut::<DBus>().session().emit_signal_to(
        owner,
        root,
        INTERFACE,
        DISMISSED,
        &(object,),
    );
}

pub fn is_owner(app: &App, call: &IncomingCall, notification_id: u32) -> bool {
    let store = app.resource::<NotificationStore>();
    let Some(entry) = store.get(notification_id) else {
        return false;
    };
    entry.sender.is_some() && entry.sender.as_ref() == call.sender()
}

pub fn reply_ok(app: &mut App, call: &IncomingCall) {
    app.resource_mut::<DBus>().reply(call, &());
}

pub fn reply_error(app: &mut App, call: &IncomingCall, name: &'static str, text: &str) {
    app.resource_mut::<DBus>().reply_error(call, name, text);
}
