//! Follows accepted files until they have arrived, or failed to. One
//! arrived is moved to the user's downloads.
//!
//! obexd gives one `Transfer1` object to a whole session, and runs its
//! `Status` from `queued` to `complete` or `error` again for each file.
//! A file obexd could not even open gets no status: it has failed once
//! the sender pushes the next one, or its session ends. obexd leaving
//! fails every file still arriving.

use std::path::PathBuf;

use mecha_wayland::dbus::MatchRule;
use mecha_wayland::prelude::*;

use super::interface::{OBEX, OBJECT_MANAGER, SERVER_PATH, TRANSFER_IFACE};
use crate::save;
use crate::signals::{FileFailed, FileReceived, Share};

/// An accepted file, still arriving.
struct Arriving {
    /// The push it came with.
    id: u64,
    share: Share,
    transfer: ObjectPath,
    /// The sender's name for it.
    name: String,
    path: PathBuf,
}

struct Received {
    bus: BusId,
    /// Any pushed file's properties changing.
    changed: MatchId,
    /// Any of obexd's objects going away.
    removed: MatchId,
    /// Where obexd is told to write files.
    cache: PathBuf,
    /// Where they go once arrived.
    downloads: PathBuf,
    files: Vec<Arriving>,
}
impl Resource for Received {}

pub(crate) fn install(app: &mut App, bus: BusId) {
    if app.has_resource::<Received>() {
        return;
    }
    let matches = app.resource_mut::<DBus>().bus(bus).map(|mut b| {
        let changed = b.add_match(
            MatchRule::signal()
                .sender(OBEX)
                .path_namespace(SERVER_PATH)
                .interface("org.freedesktop.DBus.Properties")
                .member("PropertiesChanged")
                .arg(0, TRANSFER_IFACE),
        );
        let removed = b.add_match(
            MatchRule::signal()
                .sender(OBEX)
                .interface(OBJECT_MANAGER)
                .member("InterfacesRemoved"),
        );
        (changed, removed)
    });
    let Some((changed, removed)) = matches else {
        return;
    };
    app.insert_resource(Received {
        bus,
        changed,
        removed,
        cache: cache_folder(),
        downloads: save::downloads(),
        files: Vec::new(),
    });
    app.system(on_signal).system(on_disconnect);
}

/// `obexd` in the user's cache folder: obexd's own default, which it
/// makes as it starts.
fn cache_folder() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".cache"))
        .join("obexd")
}

/// Push `id` is about to be accepted: follow its file, and say where
/// obexd is to write it.
pub(crate) fn start(
    app: &mut App,
    id: u64,
    share: Share,
    transfer: &ObjectPath,
    name: &str,
) -> PathBuf {
    // The session moved on to this file without finishing its last.
    fail(app, |f| f.transfer == *transfer);
    let mut received = app.resource_mut::<Received>();
    // With the id, files of the same name do not share a path.
    let path = received.cache.join(format!("{id}-{name}"));
    received.files.push(Arriving {
        id,
        share,
        transfer: transfer.clone(),
        name: name.to_owned(),
        path: path.clone(),
    });
    path
}

/// obexd is gone, and the files it was receiving with it.
pub(crate) fn obexd_left(app: &mut App) {
    fail(app, |_| true);
}

/// Stop following the files `which` picks.
fn take(app: &mut App, which: impl Fn(&Arriving) -> bool) -> Vec<Arriving> {
    app.resource_mut::<Received>()
        .files
        .extract_if(.., |f| which(f))
        .collect()
}

fn fail(app: &mut App, which: impl Fn(&Arriving) -> bool) {
    for Arriving { id, share, name, .. } in take(app, which) {
        failed(app, id, share, name);
    }
}

fn failed(app: &mut App, id: u64, share: Share, name: String) {
    let failed = FileFailed { id, share, name };
    tracing::warn!("obex: file {} failed: {}", failed.id, failed.name);
    app.signal(failed);
}

fn complete(app: &mut App, transfer: &ObjectPath) {
    for Arriving { id, share, name, path, .. } in take(app, |f| f.transfer == *transfer) {
        let moved = {
            let received = app.resource::<Received>();
            save::move_to(&received.downloads, &path, &name)
        };
        let path = match moved {
            Ok(path) => path,
            Err(e) => {
                tracing::error!("obex: {} could not be saved: {e}", path.display());
                failed(app, id, share, name);
                continue;
            }
        };
        let received = FileReceived {
            id,
            share,
            name,
            path,
        };
        tracing::info!(
            "obex: file {} received: {} at {}",
            received.id,
            received.name,
            received.path.display()
        );
        app.signal(received);
    }
}

fn on_signal(app: &mut App, e: &SignalReceived) {
    let (changed, removed) = {
        let received = app.resource::<Received>();
        (
            e.matches.contains(&received.changed),
            e.matches.contains(&received.removed),
        )
    };
    if changed {
        let (Some(transfer), Ok((_, props, _))) =
            (e.msg.path(), PropertiesChanged::parse(&e.msg))
        else {
            return;
        };
        match props.get_as::<String>("Status") {
            Some(Ok(s)) if s == "complete" => complete(app, transfer),
            Some(Ok(s)) if s == "error" => fail(app, |f| f.transfer == *transfer),
            _ => {}
        }
    } else if removed
        && let Ok((object, _)) = e.msg.body::<(ObjectPath, Vec<String>)>()
    {
        fail(app, |f| f.transfer == object);
    }
}

fn on_disconnect(app: &mut App, e: &BusDisconnected) {
    if app.resource::<Received>().bus == e.bus {
        fail(app, |_| true);
    }
}

/// Keep a test's files under `folder`.
#[cfg(test)]
pub(crate) fn set_folder(app: &mut App, folder: &std::path::Path) {
    let mut received = app.resource_mut::<Received>();
    received.cache = folder.join("obexd");
    received.downloads = folder.join("Downloads");
}
