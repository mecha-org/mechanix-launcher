//! The interface on the bus, and the `Request` object of each call.
//!
//! `ChooseApplication` is kept unanswered until [`ChooserAnswered`], and
//! calls are shown one at a time in arrival order. Each call exports
//! `org.freedesktop.impl.portal.Request` at its handle, so the frontend
//! can `Close` it, shown or waiting; it is unexported once the call is
//! answered.
//!
//! An app chosen is answered with an activation token for it, asked of
//! the compositor when it offers them, so the frontend can start it with
//! the focus.
//!
//! Not used, and why:
//! - `parent_window`: the sheet is a prompt over the whole screen, not
//!   attached to the calling app's window. Attaching needs
//!   `xdg_foreign`, which mecha-wayland does not have.
//! - `modal`: whether the caller's window is blocked until the user
//!   answers (`true`, the default) or keeps working (`false`). The sheet
//!   blocks more than either: it covers the whole screen as a prompt,
//!   which the compositor stacks above the edge strips, so no app and no
//!   edge swipe (home, recent apps, the panels) gets a touch until it is
//!   answered. Honouring `false` would need a window beside the caller's
//!   instead of a prompt.
//! - `activation_token` (in the options): it would let our window take
//!   the focus from the caller, but a prompt overlay is shown on top of
//!   every window, the caller's included, and takes the touch input
//!   without it.
//!
//! Only xdg-desktop-portal, the owner of `org.freedesktop.portal.Desktop`,
//! may call, and `Close` a request: any other caller gets `AccessDenied`.
//!
//! Not done, and why: xdg-desktop-portal leaving the bus closes nothing. If
//! it goes away (a crash or a restart) while the sheet
//! shows, its calls stay, and the sheet with them, until the user taps ✕
//! or an app; the answer then goes nowhere. ✕ is always there to close
//! it, so watching is not worth it.

use std::collections::{HashMap, VecDeque};

use mecha_wayland::prelude::*;

use super::{ChoicesUpdated, Chooser, ChooserAnswered, ChooserClosed, ChooserRequested};
use crate::{ACCESS_DENIED, FRONTEND, PORTAL_PATH};

const IFACE: &str = "org.freedesktop.impl.portal.AppChooser";
const REQUEST_IFACE: &str = "org.freedesktop.impl.portal.Request";
/// The interface version implemented: 2 adds the `activation_token`s.
const VERSION: u32 = 2;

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
            filename: option(&options, "filename"),
            uri: option(&options, "uri"),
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

/// A chosen app's call, waiting for the app's activation token.
struct Answering {
    pending: Pending,
    choice: String,
    request: TokenRequest,
}

struct Backend {
    bus: BusId,
    export: Option<ExportId>,
    /// The chooser shown.
    active: Option<Pending>,
    /// Those waiting, in arrival order.
    queued: VecDeque<Pending>,
    /// Chosen, waiting for their activation tokens.
    answering: Vec<Answering>,
    /// Follows who owns [`FRONTEND`].
    watch: Option<OwnerWatch>,
    /// Its owner now, the only caller taken.
    frontend: Option<BusName>,
}
impl Resource for Backend {}

impl Backend {
    fn find_mut(&mut self, handle: &str) -> Option<&mut Pending> {
        self.active
            .iter_mut()
            .chain(self.queued.iter_mut())
            .find(|p| p.chooser.handle == handle)
    }

    /// The handle whose `Request` is `export`: shown, waiting, or waiting
    /// for its token.
    fn handle_of(&self, export: ExportId) -> Option<String> {
        self.active
            .iter()
            .chain(self.queued.iter())
            .chain(self.answering.iter().map(|a| &a.pending))
            .find(|p| p.request == Some(export))
            .map(|p| p.chooser.handle.clone())
    }

    /// Whether a call holds `handle`: shown, waiting, or waiting for its
    /// token.
    fn in_use(&self, handle: &str) -> bool {
        self.active
            .iter()
            .chain(self.queued.iter())
            .chain(self.answering.iter().map(|a| &a.pending))
            .any(|p| p.chooser.handle == handle)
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
    let (export, watch) = {
        let mut dbus = app.resource_mut::<DBus>();
        match dbus.bus(bus) {
            Some(mut b) => {
                let spec = InterfaceSpec::new(IFACE)
                    .method("ChooseApplication", "ossasa{sv}", "ua{sv}")
                    .method("UpdateChoices", "oas", "")
                    .property("version", "u", Access::Read, Value::U32(VERSION));
                let export = b
                    .export(PORTAL_PATH, spec)
                    .inspect_err(|e| tracing::error!("portal: exporting AppChooser: {e:?}"))
                    .ok();
                let watch = export.is_some().then(|| b.watch_owner(FRONTEND));
                (export, watch)
            }
            None => {
                tracing::error!("portal: the session bus is not connected, no app chooser");
                (None, None)
            }
        }
    };
    let exported = export.is_some();
    app.insert_resource(Backend {
        bus,
        export,
        active: None,
        queued: VecDeque::new(),
        answering: Vec::new(),
        watch,
        frontend: None,
    });
    app.system(on_call)
        .system(on_owner)
        .system(on_answered)
        .system(on_token)
        .system(on_disconnect);
    exported
}

/// xdg-desktop-portal started, moved or stopped.
fn on_owner(app: &mut App, e: &OwnerChanged) {
    let mut backend = app.resource_mut::<Backend>();
    if backend.watch == Some(e.watch) {
        backend.frontend = e.owner.clone();
    }
}

fn on_call(app: &mut App, e: &MethodCallReceived) {
    let (ours, request_of, frontend) = {
        let backend = app.resource::<Backend>();
        (
            backend.export == Some(e.export),
            backend.handle_of(e.export),
            backend.frontend.clone(),
        )
    };
    let member = e.call.member().as_str();
    let taken = match member {
        "ChooseApplication" | "UpdateChoices" => ours,
        "Close" => request_of.is_some(),
        _ => false,
    };
    if !taken {
        return;
    }
    if frontend.is_none() || e.call.sender() != frontend.as_ref() {
        tracing::warn!(
            "portal: refused {member} from {:?}: not xdg-desktop-portal",
            e.call.sender()
        );
        app.resource_mut::<DBus>().reply_error(
            &e.call,
            ACCESS_DENIED,
            "Only xdg-desktop-portal may call the backend",
        );
        return;
    }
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
    if app.resource::<Backend>().in_use(&chooser.handle) {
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

/// Take the chooser `handle`, shown, waiting, or waiting for its token;
/// and whether it was shown. One taken while waiting for its token is
/// answered no more when the token comes.
fn take(app: &mut App, handle: &str) -> Option<(Pending, bool)> {
    let mut backend = app.resource_mut::<Backend>();
    if backend.is_shown(handle) {
        return backend.active.take().map(|p| (p, true));
    }
    if let Some(i) = backend
        .answering
        .iter()
        .position(|a| a.pending.chooser.handle == handle)
    {
        return Some((backend.answering.swap_remove(i).pending, false));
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
            answer_with_token(app, pending, choice.clone());
        }
        None => {
            tracing::info!("portal: app chooser cancelled");
            finish(app, pending, CANCELLED, Options::new());
        }
    }
    next(app);
}

/// `ChooseApplication`'s results for the app `choice`, with its
/// activation token if one came.
fn chosen(choice: String, token: Option<String>) -> Options {
    let mut results = Options::from([("choice".to_owned(), Value::Str(choice))]);
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        results.insert("activation_token".to_owned(), Value::Str(token));
    }
    results
}

/// Ask the compositor for `choice`'s activation token, and answer once it
/// comes; at once, without one, if the compositor offers none. No
/// timeout: the compositor must answer every request (`done`), and if it
/// goes away the launcher exits, ending the call with it.
fn answer_with_token(app: &mut App, pending: Pending, choice: String) {
    let can_ask = app.has_resource::<Toplevels>() && app.has_resource::<Wayland>();
    let request = can_ask
        .then(|| {
            let (toplevels, mut wl) = app.query::<(Res<Toplevels>, ResMut<Wayland>)>();
            toplevels.request_activation_token(&mut wl, &choice)
        })
        .flatten();
    let Some(request) = request else {
        return finish(app, pending, SUCCESS, chosen(choice, None));
    };
    app.resource_mut::<Backend>().answering.push(Answering {
        pending,
        choice,
        request,
    });
}

/// The token is here: answer with it.
fn on_token(app: &mut App, e: &ActivationToken) {
    let answering = {
        let mut backend = app.resource_mut::<Backend>();
        let Some(at) = backend
            .answering
            .iter()
            .position(|a| a.request == e.request)
        else {
            return;
        };
        backend.answering.swap_remove(at)
    };
    let results = chosen(answering.choice, Some(e.token.clone()));
    finish(app, answering.pending, SUCCESS, results);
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
        backend.answering.clear();
        backend.active.take().map(|p| p.chooser.handle)
    };
    if let Some(handle) = shown {
        app.signal(ChooserClosed { handle });
    }
}

#[cfg(test)]
mod tests;
