use mecha_wayland::dbus::{IncomingCall, MethodCallReceived, ObjectPath, PropertySetRequested};
use mecha_wayland::prelude::*;

use super::constants::{ERROR_INVALID_VALUE, ERROR_NOT_OWNER, ERROR_UNKNOWN_MEMBER, ROOT};
use super::interface::{OngoingError, OngoingObject, Outcome};
use super::registry::{OngoingEntry, Registry};
use crate::notification_store::NotificationStore;

pub fn export(app: &mut App, notification_id: u32, object: Box<dyn OngoingObject>) {
    let Some(path) = path(object.segment(), notification_id) else {
        return;
    };
    let export = app
        .resource_mut::<DBus>()
        .session()
        .export(path, object.spec());
    let export = match export {
        Ok(export) => export,
        Err(err) => {
            eprintln!("ongoing notification: {err:?}");
            return;
        }
    };
    app.resource_mut::<Registry>()
        .0
        .insert(notification_id, OngoingEntry { export, object });
}

pub fn unexport(app: &mut App, notification_id: u32) {
    let Some(entry) = app.resource_mut::<Registry>().0.remove(&notification_id) else {
        return;
    };
    app.resource_mut::<DBus>().session().unexport(entry.export);
}

fn path(segment: &str, notification_id: u32) -> Option<ObjectPath> {
    let path = format!("{ROOT}/{segment}/{notification_id}");
    match ObjectPath::new(&path) {
        Ok(path) => Some(path),
        Err(err) => {
            eprintln!("ongoing notification: {err}");
            None
        }
    }
}

fn check_val_notification_id_owner(
    app: &mut App,
    call: &IncomingCall,
    notification_id: u32,
) -> bool {
    let owner = app
        .resource::<NotificationStore>()
        .get(notification_id)
        .and_then(|entry| entry.sender.clone());
    if owner.as_ref() == call.sender() {
        return true;
    }
    app.resource_mut::<DBus>()
        .reply_error(call, ERROR_NOT_OWNER, "not the notification's sender");
    false
}

fn reply_error(app: &mut App, call: &IncomingCall, err: OngoingError) {
    let (name, text) = match err {
        OngoingError::InvalidValue(text) => (ERROR_INVALID_VALUE, text),
        OngoingError::UnknownMember => (ERROR_UNKNOWN_MEMBER, "no such method or property"),
    };
    app.resource_mut::<DBus>().reply_error(call, name, text);
}

pub fn on_property_set(app: &mut App, e: &PropertySetRequested) {
    let Some(notification_id) = app.resource::<Registry>().find(e.export) else {
        return;
    };
    if !check_val_notification_id_owner(app, &e.call, notification_id) {
        return;
    }
    let Some(mut entry) = app.resource_mut::<Registry>().0.remove(&notification_id) else {
        return;
    };
    let result = entry
        .object
        .set_property(app, entry.export, &e.name, &e.value);

    app.resource_mut::<Registry>()
        .0
        .insert(notification_id, entry);

    match result {
        Ok(()) => app.resource_mut::<DBus>().reply(&e.call, &()),
        Err(err) => reply_error(app, &e.call, err),
    }
}

pub fn on_call(app: &mut App, e: &MethodCallReceived) {
    let Some(notification_id) = app.resource::<Registry>().find(e.export) else {
        return;
    };
    if !check_val_notification_id_owner(app, &e.call, notification_id) {
        return;
    }
    let Some(mut entry) = app.resource_mut::<Registry>().0.remove(&notification_id) else {
        return;
    };
    let result = entry.object.call(app, &e.call);

    match result {
        Ok(Outcome::Keep) => {
            app.resource_mut::<Registry>()
                .0
                .insert(notification_id, entry);
            app.resource_mut::<DBus>().reply(&e.call, &());
        }
        Ok(Outcome::Finish) => {
            app.resource_mut::<DBus>().session().unexport(entry.export);
            app.resource_mut::<DBus>().reply(&e.call, &());
        }
        Err(err) => {
            app.resource_mut::<Registry>()
                .0
                .insert(notification_id, entry);
            reply_error(app, &e.call, err);
        }
    }
}
