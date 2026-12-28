//! Opens a received file, or its folder, through the session bus.
//!
//! - A file opens in an app the desktop portal picks for its type, or asks
//!   the user for: `org.freedesktop.portal.OpenURI`.
//! - A folder opens in the file manager, with the file selected:
//!   `org.freedesktop.FileManager1`, which the bus starts if needed.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use mecha_wayland::dbus::UnixFd;
use mecha_wayland::prelude::*;

const FILE_MANAGER: &str = "org.freedesktop.FileManager1";
const FILE_MANAGER_PATH: &str = "/org/freedesktop/FileManager1";

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const OPEN_URI: &str = "org.freedesktop.portal.OpenURI";

/// The last call, for its failure to be logged.
#[derive(Default)]
struct Opening(Option<CallId>);
impl Resource for Opening {}

pub(crate) fn install(app: &mut App) {
    app.init_resource::<Opening>().system(on_reply);
}

pub(crate) fn file(app: &mut App, file: &Path) {
    tracing::info!("obex: opening {}", file.display());
    let fd = match File::open(file) {
        Ok(opened) => UnixFd::new(OwnedFd::from(opened)),
        Err(error) => {
            tracing::error!("obex: {} can't be opened: {error}", file.display());
            return;
        }
    };
    // No parent window, and no options.
    let call = app
        .resource_mut::<DBus>()
        .session()
        .object(PORTAL, PORTAL_PATH)
        .call(OPEN_URI, "OpenFile", &("", fd, PropMap::new()));
    app.resource_mut::<Opening>().0 = Some(call);
}

pub(crate) fn folder(app: &mut App, file: &Path) {
    tracing::info!("obex: showing {} in its folder", file.display());
    // The second argument is a startup ID: none.
    let call = app
        .resource_mut::<DBus>()
        .session()
        .object(FILE_MANAGER, FILE_MANAGER_PATH)
        .call(FILE_MANAGER, "ShowItems", &(vec![uri(file)], ""));
    app.resource_mut::<Opening>().0 = Some(call);
}

fn on_reply(app: &mut App, e: &MethodReply) {
    if app.resource::<Opening>().0 != Some(e.call) {
        return;
    }
    app.resource_mut::<Opening>().0 = None;
    if let Err(error) = &e.result {
        tracing::error!("obex: opening failed: {error:?}");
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
