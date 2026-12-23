use std::collections::HashMap;

use mecha_wayland::dbus::{ExportId, MethodCallReceived, ObjectPath, PropertySetRequested};
use mecha_wayland::prelude::*;

use super::bus;
use super::constants::{ERROR_NOT_OWNER, ERROR_UNKNOWN_METHOD, ERROR_UNKNOWN_PROPERTY};
use super::object::{Call, OngoingObject};

struct Entry<K> {
    export: ExportId,
    object: K,
}

pub struct Objects<K>(HashMap<u32, Entry<K>>);

impl<K: 'static> Resource for Objects<K> {}

impl<K> Default for Objects<K> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<K> Objects<K> {
    fn find(&self, export: ExportId) -> Option<u32> {
        let (id, _) = self.0.iter().find(|(_, entry)| entry.export == export)?;
        Some(*id)
    }

    fn insert(&mut self, id: u32, export: ExportId, object: K) {
        self.0.insert(id, Entry { export, object });
    }

    fn remove(&mut self, id: u32) -> Option<ExportId> {
        let entry = self.0.remove(&id)?;
        Some(entry.export)
    }

    fn get_mut(&mut self, id: u32) -> Option<&mut Entry<K>> {
        self.0.get_mut(&id)
    }
}

pub fn create<K: OngoingObject>(app: &mut App, id: u32) -> Option<ObjectPath> {
    let path = bus::object_path(K::SEGMENT, id)?;
    let object = K::new(id);
    let export = bus::export(app, path.clone(), object.spec())?;
    app.resource_mut::<Objects<K>>().insert(id, export, object);
    Some(path)
}

pub fn unexport<K: OngoingObject>(app: &mut App, id: u32) {
    let Some(export) = app.resource_mut::<Objects<K>>().remove(id) else {
        return;
    };
    bus::unexport(app, export);
}

pub fn on_call<K: OngoingObject>(app: &mut App, e: &MethodCallReceived) {
    let Some(id) = app.resource::<Objects<K>>().find(e.export) else {
        return;
    };
    if !bus::is_owner(app, &e.call, id) {
        return bus::reply_error(app, &e.call, ERROR_NOT_OWNER, "not the creator");
    }
    let member = e.call.member();
    match call::<K>(app, id, member.as_str()) {
        Some(Call::Finish) => {
            unexport::<K>(app, id);
            bus::reply_ok(app, &e.call);
        }
        None => bus::reply_error(app, &e.call, ERROR_UNKNOWN_METHOD, "no such method"),
    }
}

pub fn on_property_set<K: OngoingObject>(app: &mut App, e: &PropertySetRequested) {
    let Some(id) = app.resource::<Objects<K>>().find(e.export) else {
        return;
    };
    if !bus::is_owner(app, &e.call, id) {
        return bus::reply_error(app, &e.call, ERROR_NOT_OWNER, "not the creator");
    }
    let Some((export, change)) = set::<K>(app, id, e) else {
        return bus::reply_error(app, &e.call, ERROR_UNKNOWN_PROPERTY, "no such property");
    };
    bus::publish(app, export, &e.name, K::value(change));
    K::changed(app, id, change);
    bus::reply_ok(app, &e.call);
}

fn call<K: OngoingObject>(app: &mut App, id: u32, member: &str) -> Option<Call> {
    let mut objects = app.resource_mut::<Objects<K>>();
    let entry = objects.get_mut(id)?;
    entry.object.call(member)
}

fn set<K: OngoingObject>(
    app: &mut App,
    id: u32,
    e: &PropertySetRequested,
) -> Option<(ExportId, K::Change)> {
    let mut objects = app.resource_mut::<Objects<K>>();
    let entry = objects.get_mut(id)?;
    let change = entry.object.set(&e.name, &e.value)?;
    Some((entry.export, change))
}

pub fn spawn_view<K: OngoingObject, W: Widget>(s: &mut Spawner<'_, W>, parent: NodeId, id: u32) {
    let view = s
        .resource::<Objects<K>>()
        .0
        .get(&id)
        .map(|entry| entry.object.view());
    let Some(view) = view else {
        return;
    };
    s.spawn(parent, view);
}
