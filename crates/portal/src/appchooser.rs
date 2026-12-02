//! `org.freedesktop.impl.portal.AppChooser`: the "Open with…" sheet.
//!
//! The frontend has already found the apps that open the file or link,
//! and calls `ChooseApplication` with their desktop IDs when it needs the
//! user to pick one.
//!
//! For now (plan step 2) a call is only logged and answered "cancelled",
//! to check that the frontend reaches us. No UI yet.

use std::collections::HashMap;

use mecha_wayland::prelude::*;

use crate::PORTAL_PATH;

const IFACE: &str = "org.freedesktop.impl.portal.AppChooser";

const INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";

/// `ChooseApplication`'s response: the user cancelled.
const CANCELLED: u32 = 1;

type Options = HashMap<String, Value>;
type ChooseArgs = (ObjectPath, String, String, Vec<String>, Options);

/// One `ChooseApplication`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Chooser {
    /// The call's `Request` object path.
    handle: String,
    /// The asking app's ID; empty for one outside a sandbox.
    app_id: String,
    /// Desktop IDs without `.desktop`, as the frontend ranked them.
    choices: Vec<String>,
    /// The app chosen last time for this content type.
    last_choice: Option<String>,
    /// The MIME type, e.g. `image/png`.
    content_type: Option<String>,
    /// The file's name or the link being opened.
    target: Option<String>,
}

/// A non-empty string option.
fn option(options: &Options, key: &str) -> Option<String> {
    options
        .get(key)
        .and_then(|v| v.get::<String>().ok())
        .filter(|s| !s.is_empty())
}

impl Chooser {
    fn from_args((handle, app_id, _parent_window, choices, options): ChooseArgs) -> Chooser {
        Chooser {
            handle: handle.as_str().to_owned(),
            app_id,
            choices,
            last_choice: option(&options, "last_choice"),
            content_type: option(&options, "content_type"),
            target: option(&options, "filename").or_else(|| option(&options, "uri")),
        }
    }
}

struct Backend {
    export: Option<ExportId>,
}
impl Resource for Backend {}

/// Export the interface on `bus`; false if that failed.
pub(crate) fn install(app: &mut App, bus: BusId) -> bool {
    if app.has_resource::<Backend>() {
        return app.resource::<Backend>().export.is_some();
    }
    let export = {
        let mut dbus = app.resource_mut::<DBus>();
        match dbus.bus(bus) {
            Some(mut b) => {
                let spec =
                    InterfaceSpec::new(IFACE).method("ChooseApplication", "ossasa{sv}", "ua{sv}");
                b.export(PORTAL_PATH, spec)
                    .inspect_err(|e| tracing::error!("portal: exporting AppChooser: {e:?}"))
                    .ok()
            }
            None => {
                tracing::error!("portal: the session bus is not connected, no app chooser");
                None
            }
        }
    };
    let exported = export.is_some();
    app.insert_resource(Backend { export });
    app.system(on_call);
    exported
}

fn on_call(app: &mut App, e: &MethodCallReceived) {
    if app.resource::<Backend>().export != Some(e.export)
        || e.call.member().as_str() != "ChooseApplication"
    {
        return;
    }
    let chooser = match e.call.args::<ChooseArgs>() {
        Ok(args) => Chooser::from_args(args),
        Err(error) => {
            tracing::error!("portal: ChooseApplication: bad arguments: {error:?}");
            app.resource_mut::<DBus>()
                .reply_error(&e.call, INVALID_ARGS, "Bad arguments");
            return;
        }
    };
    tracing::info!("portal: app chooser requested: {chooser:?}");
    app.resource_mut::<DBus>()
        .reply(&e.call, &(CANCELLED, Options::new()));
}

#[cfg(test)]
mod tests;
