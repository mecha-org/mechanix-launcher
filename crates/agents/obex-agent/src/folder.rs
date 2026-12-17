//! Opens the folder of a received file, with it selected, in the file
//! manager: `org.freedesktop.FileManager1` on the session bus, which
//! starts it if needed.

use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use mecha_wayland::prelude::*;

const FILE_MANAGER: &str = "org.freedesktop.FileManager1";
const PATH: &str = "/org/freedesktop/FileManager1";

/// The last `ShowItems`, for its failure to be logged.
#[derive(Default)]
struct Showing(Option<CallId>);
impl Resource for Showing {}

pub(crate) fn install(app: &mut App) {
    app.init_resource::<Showing>().system(on_reply);
}

pub(crate) fn show(app: &mut App, file: &Path) {
    tracing::info!("obex: showing {} in its folder", file.display());
    // The second argument is a startup ID: none.
    let call = app
        .resource_mut::<DBus>()
        .session()
        .object(FILE_MANAGER, PATH)
        .call(FILE_MANAGER, "ShowItems", &(vec![uri(file)], ""));
    app.resource_mut::<Showing>().0 = Some(call);
}

fn on_reply(app: &mut App, e: &MethodReply) {
    if app.resource::<Showing>().0 != Some(e.call) {
        return;
    }
    app.resource_mut::<Showing>().0 = None;
    if let Err(error) = &e.result {
        tracing::error!("obex: the file manager could not show the file: {error:?}");
    }
}

/// `path` as a `file://` URI, percent-encoded.
fn uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            uri.push(b.into());
        } else {
            uri += &format!("%{b:02X}");
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uri_encodes_what_is_special_in_one() {
        assert_eq!(
            uri(Path::new("/a b#c?d%.jpg")),
            "file:///a%20b%23c%3Fd%25.jpg"
        );
        assert_eq!(uri(Path::new("/é.jpg")), "file:///%C3%A9.jpg");
    }
}
