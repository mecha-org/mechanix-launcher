//! The pushed file and who sends it, read before the push is shown:
//! the `org.bluez.obex.Transfer1` for its name and size, then its
//! `org.bluez.obex.Session1` for the sending device's address.
//!
//! No file name rejects the push; no address only leaves the device
//! unknown.

use mecha_wayland::prelude::*;

use super::agent;
use super::interface::{OBEX, SESSION_IFACE, TRANSFER_IFACE};
use crate::signals::FileInfo;

/// What a `GetAll` in flight reads.
enum Stage {
    Transfer,
    /// The transfer's session, its file read already.
    Session(FileInfo),
}

/// `GetAll` calls in flight: the push each is for, and what it reads.
struct Reads {
    bus: BusId,
    calls: Vec<(CallId, u64, Stage)>,
}
impl Resource for Reads {}

pub(crate) fn install(app: &mut App, bus: BusId) {
    if app.has_resource::<Reads>() {
        return;
    }
    app.insert_resource(Reads {
        bus,
        calls: Vec::new(),
    });
    app.system(on_reply).system(on_disconnect);
}

/// Read push `id`'s transfer, then its session; a bus that is gone
/// fails it at once.
pub(crate) fn read(app: &mut App, id: u64, path: &ObjectPath) {
    if !get_all(app, id, path, TRANSFER_IFACE, Stage::Transfer) {
        agent::file_read(app, id, None, None);
    }
}

/// Send `GetAll(iface)` on `path`; false if the bus is gone.
fn get_all(app: &mut App, id: u64, path: &ObjectPath, iface: &'static str, stage: Stage) -> bool {
    let bus = app.resource::<Reads>().bus;
    let call = {
        let mut dbus = app.resource_mut::<DBus>();
        dbus.bus(bus)
            .map(|b| b.object(OBEX, path.clone()).get_all(iface))
    };
    let Some(call) = call else {
        return false;
    };
    app.resource_mut::<Reads>().calls.push((call, id, stage));
    true
}

/// The file the properties name; `None` without a name to save it under.
pub(crate) fn file_info(props: &PropMap) -> Option<FileInfo> {
    let name = match props.get_as::<String>("Name") {
        Some(Ok(name)) => save_name(&name)?,
        _ => return None,
    };
    let size = match props.get_as::<u64>("Size") {
        Some(Ok(size)) => Some(size),
        _ => None,
    };
    Some(FileInfo { name, size })
}

/// The sender's name without any folder, so it stays in obexd's own;
/// `None` if nothing is left to name a file.
fn save_name(name: &str) -> Option<String> {
    let name = name.rsplit('/').next().unwrap_or("").trim();
    match name {
        "" | "." | ".." => None,
        name => Some(name.to_owned()),
    }
}

/// The session's remote address: `Destination`, as obexd names it.
fn address(props: &PropMap) -> Option<String> {
    match props.get_as::<String>("Destination") {
        Some(Ok(a)) if !a.trim().is_empty() => Some(a.trim().to_owned()),
        _ => None,
    }
}

fn on_reply(app: &mut App, e: &MethodReply) {
    let (id, stage) = {
        let mut reads = app.resource_mut::<Reads>();
        let Some(i) = reads.calls.iter().position(|(c, ..)| *c == e.call) else {
            return;
        };
        let (_, id, stage) = reads.calls.remove(i);
        (id, stage)
    };
    let props = match &e.result {
        Ok(msg) => match msg.body::<(PropMap,)>() {
            Ok((props,)) => Some(props),
            Err(error) => {
                tracing::warn!("obex: the push's properties: bad reply: {error:?}");
                None
            }
        },
        Err(error) => {
            tracing::warn!("obex: reading the push's properties: {error:?}");
            None
        }
    };
    match stage {
        Stage::Transfer => {
            let Some(file) = props.as_ref().and_then(file_info) else {
                agent::file_read(app, id, None, None);
                return;
            };
            let session = props.as_ref().and_then(|p| match p.get_as::<ObjectPath>("Session") {
                Some(Ok(path)) => Some(path),
                _ => None,
            });
            let Some(session) = session else {
                agent::file_read(app, id, Some(file), None);
                return;
            };
            if agent::accept_in_session(app, id, &session, &file) {
                return;
            }
            if !get_all(app, id, &session, SESSION_IFACE, Stage::Session(file.clone())) {
                agent::file_read(app, id, Some(file), None);
            }
        }
        Stage::Session(file) => {
            let address = props.as_ref().and_then(address);
            agent::file_read(app, id, Some(file), address);
        }
    }
}

fn on_disconnect(app: &mut App, e: &BusDisconnected) {
    let mut reads = app.resource_mut::<Reads>();
    if reads.bus == e.bus {
        reads.calls.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(name: Option<&str>, size: Option<u64>) -> PropMap {
        let mut props = PropMap::new();
        if let Some(name) = name {
            props.insert("Name".to_owned(), Value::Str(name.to_owned()));
        }
        if let Some(size) = size {
            props.insert("Size".to_owned(), Value::U64(size));
        }
        props
    }

    #[test]
    fn name_and_size_are_read() {
        assert_eq!(
            file_info(&props(Some("photo.jpg"), Some(2_100_000))),
            Some(FileInfo {
                name: "photo.jpg".into(),
                size: Some(2_100_000)
            })
        );
    }

    #[test]
    fn the_size_may_be_missing() {
        assert_eq!(file_info(&props(Some("a.txt"), None)).unwrap().size, None);
    }

    #[test]
    fn without_a_name_there_is_no_file() {
        assert_eq!(file_info(&props(None, Some(1))), None);
        assert_eq!(file_info(&props(Some("  "), Some(1))), None);
    }

    #[test]
    fn folders_are_dropped_from_the_name() {
        assert_eq!(save_name("../../.bashrc").as_deref(), Some(".bashrc"));
        assert_eq!(save_name("/etc/passwd").as_deref(), Some("passwd"));
        assert_eq!(save_name("dir/"), None);
        assert_eq!(save_name(".."), None);
        assert_eq!(save_name("."), None);
    }

    #[test]
    fn the_address_is_the_destination() {
        let mut p = PropMap::new();
        assert_eq!(address(&p), None);
        p.insert("Destination".into(), Value::Str("AA:BB:CC:DD:EE:FF".into()));
        assert_eq!(address(&p).as_deref(), Some("AA:BB:CC:DD:EE:FF"));
        p.insert("Destination".into(), Value::Str(" ".into()));
        assert_eq!(address(&p), None);
    }
}
