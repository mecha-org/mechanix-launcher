//! The interface on the bus, and the `Request` object of each call.
//!
//! `ChooseApplication` is kept unanswered until [`ChooserAnswered`], and
//! calls are shown one at a time in arrival order. Each call exports
//! `org.freedesktop.impl.portal.Request` at its handle, so the frontend
//! can `Close` it, shown or waiting; it is unexported once the call is
//! answered.

use std::collections::{HashMap, VecDeque};

use mecha_wayland::prelude::*;

use super::{ChoicesUpdated, Chooser, ChooserAnswered, ChooserClosed, ChooserRequested};
use crate::PORTAL_PATH;

const IFACE: &str = "org.freedesktop.impl.portal.AppChooser";
const REQUEST_IFACE: &str = "org.freedesktop.impl.portal.Request";

const INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";
const NOT_FOUND: &str = "org.freedesktop.portal.Error.NotFound";

/// `ChooseApplication`'s response codes.
const SUCCESS: u32 = 0;
const CANCELLED: u32 = 1;
/// Ended some other way: the frontend closed it.
const ENDED: u32 = 2;

type Options = HashMap<String, Value>;
type ChooseArgs = (ObjectPath, String, String, Vec<String>, Options);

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

/// A chooser, its `ChooseApplication` call kept unanswered, and its
/// exported `Request`.
struct Pending {
    chooser: Chooser,
    call: IncomingCall,
    request: Option<ExportId>,
}

struct Backend {
    bus: BusId,
    export: Option<ExportId>,
    /// The chooser shown.
    active: Option<Pending>,
    /// Those waiting, in arrival order.
    queued: VecDeque<Pending>,
}
impl Resource for Backend {}

impl Backend {
    fn find_mut(&mut self, handle: &str) -> Option<&mut Pending> {
        self.active
            .iter_mut()
            .chain(self.queued.iter_mut())
            .find(|p| p.chooser.handle == handle)
    }

    /// The handle whose `Request` is `export`.
    fn handle_of(&self, export: ExportId) -> Option<String> {
        self.active
            .iter()
            .chain(self.queued.iter())
            .find(|p| p.request == Some(export))
            .map(|p| p.chooser.handle.clone())
    }

    fn is_shown(&self, handle: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|p| p.chooser.handle == handle)
    }
}

/// Export the interface on `bus`; false if that failed.
pub(super) fn install(app: &mut App, bus: BusId) -> bool {
    if app.has_resource::<Backend>() {
        return app.resource::<Backend>().export.is_some();
    }
    let export = {
        let mut dbus = app.resource_mut::<DBus>();
        match dbus.bus(bus) {
            Some(mut b) => {
                let spec = InterfaceSpec::new(IFACE)
                    .method("ChooseApplication", "ossasa{sv}", "ua{sv}")
                    .method("UpdateChoices", "oas", "");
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
    app.insert_resource(Backend {
        bus,
        export,
        active: None,
        queued: VecDeque::new(),
    });
    app.system(on_call)
        .system(on_answered)
        .system(on_disconnect);
    exported
}

fn on_call(app: &mut App, e: &MethodCallReceived) {
    let (ours, request_of) = {
        let backend = app.resource::<Backend>();
        (
            backend.export == Some(e.export),
            backend.handle_of(e.export),
        )
    };
    if ours {
        match e.call.member().as_str() {
            "ChooseApplication" => choose(app, &e.call),
            "UpdateChoices" => update(app, &e.call),
            _ => {}
        }
    } else if let Some(handle) = request_of
        && e.call.member().as_str() == "Close"
    {
        close(app, &handle);
        app.resource_mut::<DBus>().reply(&e.call, &());
    }
}

fn choose(app: &mut App, call: &IncomingCall) {
    let chooser = match call.args::<ChooseArgs>() {
        Ok(args) => Chooser::from_args(args),
        Err(error) => {
            tracing::error!("portal: ChooseApplication: bad arguments: {error:?}");
            app.resource_mut::<DBus>()
                .reply_error(call, INVALID_ARGS, "Bad arguments");
            return;
        }
    };
    if app
        .resource_mut::<Backend>()
        .find_mut(&chooser.handle)
        .is_some()
    {
        app.resource_mut::<DBus>()
            .reply_error(call, INVALID_ARGS, "Handle already in use");
        return;
    }
    tracing::info!("portal: app chooser requested: {chooser:?}");
    let bus = app.resource::<Backend>().bus;
    // Valid: it arrived as an object path.
    let path = ObjectPath::new(&chooser.handle).ok();
    let request = {
        let mut dbus = app.resource_mut::<DBus>();
        let bus = dbus.bus(bus);
        bus.zip(path).and_then(|(mut b, path)| {
            let spec = InterfaceSpec::new(REQUEST_IFACE).method("Close", "", "");
            b.export(path, spec)
                .inspect_err(|e| tracing::warn!("portal: exporting the request: {e:?}"))
                .ok()
        })
    };
    app.resource_mut::<Backend>().queued.push_back(Pending {
        chooser,
        call: call.clone(),
        request,
    });
    next(app);
}

/// Show the next chooser, if none is shown.
fn next(app: &mut App) {
    let chooser = {
        let mut backend = app.resource_mut::<Backend>();
        if backend.active.is_some() {
            return;
        }
        let Some(pending) = backend.queued.pop_front() else {
            return;
        };
        let chooser = pending.chooser.clone();
        backend.active = Some(pending);
        chooser
    };
    app.signal(ChooserRequested(chooser));
}

fn update(app: &mut App, call: &IncomingCall) {
    let Ok((handle, choices)) = call.args::<(ObjectPath, Vec<String>)>() else {
        app.resource_mut::<DBus>()
            .reply_error(call, INVALID_ARGS, "Bad arguments");
        return;
    };
    let handle = handle.as_str().to_owned();
    let shown = {
        let mut backend = app.resource_mut::<Backend>();
        let shown = backend.is_shown(&handle);
        backend
            .find_mut(&handle)
            .map(|p| p.chooser.choices = choices.clone())
            .map(|()| shown)
    };
    let Some(shown) = shown else {
        app.resource_mut::<DBus>()
            .reply_error(call, NOT_FOUND, "Request not found");
        return;
    };
    app.resource_mut::<DBus>().reply(call, &());
    if shown {
        app.signal(ChoicesUpdated { handle, choices });
    }
}

/// Take the chooser `handle`, shown or waiting; and whether it was shown.
fn take(app: &mut App, handle: &str) -> Option<(Pending, bool)> {
    let mut backend = app.resource_mut::<Backend>();
    if backend.is_shown(handle) {
        return backend.active.take().map(|p| (p, true));
    }
    let i = backend
        .queued
        .iter()
        .position(|p| p.chooser.handle == handle)?;
    backend.queued.remove(i).map(|p| (p, false))
}

/// Answer `pending`'s call, and take its `Request` off the bus.
fn finish(app: &mut App, pending: Pending, response: u32, results: Options) {
    let mut dbus = app.resource_mut::<DBus>();
    dbus.reply(&pending.call, &(response, results));
    if let Some(request) = pending.request
        && let Some(mut b) = dbus.bus(request.bus)
    {
        b.unexport(request);
    }
}

/// The frontend closed `handle`: end its call, and hide it if shown.
fn close(app: &mut App, handle: &str) {
    let Some((pending, shown)) = take(app, handle) else {
        return;
    };
    tracing::info!("portal: app chooser {handle} closed");
    finish(app, pending, ENDED, Options::new());
    if shown {
        app.signal(ChooserClosed {
            handle: handle.to_owned(),
        });
        next(app);
    }
}

fn on_answered(app: &mut App, e: &ChooserAnswered) {
    if !app.resource::<Backend>().is_shown(&e.handle) {
        return;
    }
    let Some((pending, _)) = take(app, &e.handle) else {
        return;
    };
    match &e.choice {
        Some(choice) => {
            tracing::info!("portal: {choice} chosen");
            let results = Options::from([("choice".to_owned(), Value::Str(choice.clone()))]);
            finish(app, pending, SUCCESS, results);
        }
        None => {
            tracing::info!("portal: app chooser cancelled");
            finish(app, pending, CANCELLED, Options::new());
        }
    }
    next(app);
}

/// The bus is gone, and the frontend's calls with it: drop them, and
/// hide the one shown.
fn on_disconnect(app: &mut App, e: &BusDisconnected) {
    let shown = {
        let mut backend = app.resource_mut::<Backend>();
        if e.bus != backend.bus {
            return;
        }
        backend.queued.clear();
        backend.active.take().map(|p| p.chooser.handle)
    };
    if let Some(handle) = shown {
        app.signal(ChooserClosed { handle });
    }
}

#[cfg(test)]
mod tests;
