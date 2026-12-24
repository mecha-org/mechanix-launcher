use std::collections::HashMap;

use mecha_wayland::dbus::{Body, ExportId, MethodCallReceived, ObjectPath, PropertySetRequested};
use mecha_wayland::prelude::*;

use super::bus;
use super::constants::{ERROR_NOT_OWNER, ERROR_UNKNOWN_PROPERTY};
use super::interface::CardPlace;
use super::object::OngoingObject;
use crate::notification_store::NotificationStore;

struct Entry<K> {
    export: Option<ExportId>,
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
        let (id, _) = self
            .0
            .iter()
            .find(|(_, entry)| entry.export == Some(export))?;
        Some(*id)
    }

    fn insert(&mut self, id: u32, export: ExportId, object: K) {
        let export = Some(export);
        self.0.insert(id, Entry { export, object });
    }

    fn remove(&mut self, id: u32) -> Option<ExportId> {
        self.0.remove(&id)?.export
    }

    pub fn object_mut(&mut self, id: u32) -> Option<&mut K> {
        let entry = self.0.get_mut(&id)?;
        Some(&mut entry.object)
    }

    fn close(&mut self, id: u32) -> Option<ExportId> {
        self.0.get_mut(&id)?.export.take()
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

pub fn prune<K: OngoingObject>(app: &mut App) {
    let ids: Vec<u32> = app.resource::<Objects<K>>().0.keys().copied().collect();
    for id in ids {
        if app.resource::<NotificationStore>().get(id).is_some() {
            continue;
        }
        let export = app.resource_mut::<Objects<K>>().remove(id);
        if let Some(export) = export {
            bus::unexport(app, export);
        }
    }
}

pub fn close<K: OngoingObject>(app: &mut App, id: u32) {
    let export = app.resource_mut::<Objects<K>>().close(id);
    if let Some(export) = export {
        bus::unexport(app, export);
    }
}

pub fn emit_to_owner<K: OngoingObject, B: Body>(
    app: &mut App,
    id: u32,
    interface: &'static str,
    member: &'static str,
    body: &B,
) {
    let Some(path) = bus::object_path(K::SEGMENT, id) else {
        return;
    };
    bus::emit_to_owner(app, id, path, interface, member, body);
}

pub fn on_call<K: OngoingObject>(app: &mut App, e: &MethodCallReceived) {
    let Some(id) = app.resource::<Objects<K>>().find(e.export) else {
        return;
    };
    if !bus::is_owner(app, &e.call, id) {
        return bus::reply_error(app, &e.call, ERROR_NOT_OWNER, "not the creator");
    }
    match K::call(app, id, &e.call) {
        Ok(()) => bus::reply_ok(app, &e.call),
        Err(err) => {
            let (name, text) = err.reply();
            bus::reply_error(app, &e.call, name, text);
        }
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

fn set<K: OngoingObject>(
    app: &mut App,
    id: u32,
    e: &PropertySetRequested,
) -> Option<(ExportId, K::Change)> {
    let mut objects = app.resource_mut::<Objects<K>>();
    let entry = objects.get_mut(id)?;
    let change = entry.object.set(&e.name, &e.value)?;
    Some((entry.export?, change))
}

pub fn spawn_view<K: OngoingObject, W: Widget>(
    s: &mut Spawner<'_, W>,
    parent: NodeId,
    id: u32,
    place: CardPlace,
) {
    let view = s
        .resource::<Objects<K>>()
        .0
        .get(&id)
        .map(|entry| entry.object.view(place));
    let Some(view) = view else {
        return;
    };
    s.spawn(parent, view);
}
