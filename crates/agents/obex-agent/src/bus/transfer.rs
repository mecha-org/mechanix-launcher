//! The pushed file as the dialog shows it, read from its
//! `org.bluez.obex.Transfer1` before the push is shown.

use mecha_wayland::prelude::*;

use super::agent;
use super::interface::{OBEX, TRANSFER_IFACE};
use crate::signals::FileInfo;

/// `GetAll` calls in flight, and the push each is for.
struct Reads {
    bus: BusId,
    calls: Vec<(CallId, u64)>,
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

/// Read push `id`'s transfer; a bus that is gone fails it at once.
pub(crate) fn read(app: &mut App, id: u64, path: &ObjectPath) {
    let bus = app.resource::<Reads>().bus;
    let call = {
        let mut dbus = app.resource_mut::<DBus>();
        dbus.bus(bus)
            .map(|b| b.object(OBEX, path.clone()).get_all(TRANSFER_IFACE))
    };
    match call {
        Some(call) => app.resource_mut::<Reads>().calls.push((call, id)),
        None => agent::file_read(app, id, None),
    }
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

fn on_reply(app: &mut App, e: &MethodReply) {
    let id = {
        let mut reads = app.resource_mut::<Reads>();
        let Some(i) = reads.calls.iter().position(|(c, _)| *c == e.call) else {
            return;
        };
        reads.calls.remove(i).1
    };
    let file = match &e.result {
        Ok(msg) => match msg.body::<(PropMap,)>() {
            Ok((props,)) => file_info(&props),
            Err(error) => {
                tracing::warn!("obex: the transfer's properties: bad reply: {error:?}");
                None
            }
        },
        Err(error) => {
            tracing::warn!("obex: reading the transfer's properties: {error:?}");
            None
        }
    };
    agent::file_read(app, id, file);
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
}
