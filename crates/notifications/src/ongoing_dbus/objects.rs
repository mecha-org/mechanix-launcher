use std::collections::HashMap;

use mecha_wayland::dbus::{
    Body, BusName, ExportId, MethodCallReceived, ObjectPath, OwnerChanged, OwnerWatch,
    PropertySetRequested,
};
use mecha_wayland::prelude::*;

use super::bus;
use super::constants::{ERROR_NOT_OWNER, ERROR_UNKNOWN_PROPERTY};
use super::interface::CardPlace;
use super::object::OngoingObject;
use crate::notification_store::NotificationStore;

struct Entry<K> {
    export: Option<ExportId>,
    owner: Option<BusName>,
    watch: Option<OwnerWatch>,
    object: K,
}

impl<K> Entry<K> {
    fn new(export: ExportId, owner: Option<BusName>, watch: Option<OwnerWatch>, object: K) -> Self {
        Self {
            export: Some(export),
            owner,
            watch,
            object,
        }
    }

    fn is_running(&self) -> bool {
        self.export.is_some()
    }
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

    fn find_watch(&self, watch: OwnerWatch) -> Option<u32> {
        let (id, _) = self
            .0
            .iter()
            .find(|(_, entry)| entry.watch == Some(watch))?;
        Some(*id)
    }

    fn insert(&mut self, id: u32, entry: Entry<K>) {
        self.0.insert(id, entry);
    }

    fn remove(&mut self, id: u32) -> Option<Entry<K>> {
        self.0.remove(&id)
    }

    pub fn object_mut(&mut self, id: u32) -> Option<&mut K> {
        let entry = self.0.get_mut(&id)?;
        Some(&mut entry.object)
    }

    fn get_mut(&mut self, id: u32) -> Option<&mut Entry<K>> {
        self.0.get_mut(&id)
    }
}

pub fn create<K: OngoingObject>(app: &mut App, id: u32) -> Option<ObjectPath> {
    let path = bus::object_path(K::SEGMENT, id)?;
    let object = K::new(id);
    let export = bus::export(app, path.clone(), object.spec())?;
    let owner = bus::owner(app, id);
    let watch = owner.clone().map(|owner| bus::watch_owner(app, owner));
    let entry = Entry::new(export, owner, watch, object);
    app.resource_mut::<Objects<K>>().insert(id, entry);
    Some(path)
}

pub fn prune<K: OngoingObject>(app: &mut App) {
    let ids: Vec<u32> = app.resource::<Objects<K>>().0.keys().copied().collect();
    for id in ids {
        if app.resource::<NotificationStore>().get(id).is_some() {
            continue;
        }
        let removed = app.resource_mut::<Objects<K>>().remove(id);
        let Some(entry) = removed else {
            continue;
        };
        tell_dismissed(app, id, &entry);
        release(app, entry.export, entry.watch);
    }
}

fn tell_dismissed<K: OngoingObject>(app: &mut App, id: u32, entry: &Entry<K>) {
    if !entry.is_running() {
        return;
    }
    let Some(owner) = entry.owner.clone() else {
        return;
    };
    let Some(path) = bus::object_path(K::SEGMENT, id) else {
        return;
    };
    bus::emit_dismissed(app, owner, path);
}

pub fn close<K: OngoingObject>(app: &mut App, id: u32) {
    let mut objects = app.resource_mut::<Objects<K>>();
    let Some(entry) = objects.get_mut(id) else {
        return;
    };
    let export = entry.export.take();
    let watch = entry.watch.take();
    drop(objects);

    release(app, export, watch);
}

fn release(app: &mut App, export: Option<ExportId>, watch: Option<OwnerWatch>) {
    if let Some(export) = export {
        bus::unexport(app, export);
    }
    if let Some(watch) = watch {
        bus::unwatch_owner(app, watch);
    }
}

pub fn on_owner_changed<K: OngoingObject>(app: &mut App, e: &OwnerChanged) {
    if e.owner.is_some() {
        return;
    }
    let Some(id) = app.resource::<Objects<K>>().find_watch(e.watch) else {
        return;
    };
    K::client_gone(app, id);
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
