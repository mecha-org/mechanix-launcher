//! The prompter on the session bus: `org.gnome.keyring.SystemPrompter`,
//! serving gcr's `org.gnome.keyring.internal.Prompter` at
//! `/org/gnome/keyring/Prompter`, as gcr's `GcrSystemPrompter` does in
//! its single mode.
//!
//! A client (oo7's daemon, gnome-keyring, pinentry-gnome3: anything
//! prompting through gcr) is known by its unique name and the path of the
//! callback object it exports. It asks with `BeginPrompting` and waits in
//! line; one prompts at a time. Its turn comes as a call to its
//! callback's `PromptReady`, with an empty reply and the prompter's half
//! of a secret exchange. It then calls `PerformPrompt`, with the
//! properties that changed and its own half, and the dialog shows. The
//! answer goes back as `PromptReady` again: `yes` or `no`, the properties
//! the user changed, and the exchange, carrying the password encrypted.
//! The client may prompt again (a wrong password) or `StopPrompting`,
//! which closes the dialog and calls its `PromptDone`.
//!
//! A client that leaves the bus, or whose callback fails, loses its turn
//! without `PromptDone`; the next in line gets it.
//!
//! Where this takes more than gcr does: a `PerformPrompt` may come before
//! the reply to the `PromptReady` that made it possible, as oo7 sends it
//! from within its handler; and a client leaving hands the turn on.
//!
//! Any client on the session bus may prompt, as with gcr: this is what
//! keyrings and gpg use to ask for passwords, so it can't pick its
//! callers.

use std::collections::VecDeque;

use mecha_wayland::prelude::*;

use crate::exchange::Exchange;
use crate::signals::{Answer, Kind, PromptAnswered, PromptClosed, PromptShown, Properties};

pub const PROMPTER_NAME: &str = "org.gnome.keyring.SystemPrompter";
pub const PROMPTER_PATH: &str = "/org/gnome/keyring/Prompter";
const PROMPTER_IFACE: &str = "org.gnome.keyring.internal.Prompter";
const CALLBACK_IFACE: &str = "org.gnome.keyring.internal.Prompter.Callback";

const FAILED: &str = "org.freedesktop.DBus.Error.Failed";
const INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";

/// A prompting client: its unique name, and its callback's path.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Client {
    name: BusName,
    path: ObjectPath,
}

/// The prompting client whose turn it is.
struct Active {
    client: Client,
    id: u64,
    exchange: Exchange,
    properties: Properties,
    /// The dialog shows its prompt; until answered, another
    /// `PerformPrompt` is refused.
    showing: bool,
    /// The last `PromptReady`, until its reply.
    ready_call: Option<CallId>,
}

pub(crate) struct Prompter {
    bus: BusId,
    export: Option<ExportId>,
    active: Option<Active>,
    waiting: VecDeque<Client>,
    /// One per name prompting, to hear it leave.
    watches: Vec<(BusName, OwnerWatch)>,
    next_id: u64,
}
impl Resource for Prompter {}

/// Export the prompter on `bus` and ask for its name; false if that
/// failed.
pub(crate) fn install(app: &mut App, bus: BusId) -> bool {
    if app.has_resource::<Prompter>() {
        return app.resource::<Prompter>().export.is_some();
    }
    let export = {
        let mut dbus = app.resource_mut::<DBus>();
        match dbus.bus(bus) {
            Some(mut b) => {
                let spec = InterfaceSpec::new(PROMPTER_IFACE)
                    .method("BeginPrompting", "o", "")
                    .method("PerformPrompt", "osa{sv}s", "")
                    .method("StopPrompting", "o", "");
                let export = b
                    .export(PROMPTER_PATH, spec)
                    .inspect_err(|e| tracing::error!("keyring: exporting the prompter: {e:?}"))
                    .ok();
                if export.is_some() {
                    // Over a prompter already there (gcr's own): the
                    // shell's is the session's.
                    b.request_name(PROMPTER_NAME, NameFlags::REPLACE_EXISTING);
                }
                export
            }
            None => {
                tracing::error!("keyring: the bus is not connected, no prompter");
                None
            }
        }
    };
    let exported = export.is_some();
    app.insert_resource(Prompter {
        bus,
        export,
        active: None,
        waiting: VecDeque::new(),
        watches: Vec::new(),
        next_id: 1,
    });
    app.system(on_call)
        .system(on_reply)
        .system(on_answer)
        .system(on_owner)
        .system(on_name_lost)
        .system(on_disconnect);
    exported
}

fn on_call(app: &mut App, e: &MethodCallReceived) {
    if app.resource::<Prompter>().export != Some(e.export) {
        return;
    }
    let Some(name) = e.call.sender().cloned() else {
        app.resource_mut::<DBus>()
            .reply_error(&e.call, FAILED, "No sender");
        return;
    };
    match e.call.member().as_str() {
        "BeginPrompting" => begin(app, &e.call, name),
        "PerformPrompt" => perform(app, &e.call, name),
        "StopPrompting" => stop_call(app, &e.call, name),
        _ => {}
    }
}

fn begin(app: &mut App, call: &IncomingCall, name: BusName) {
    let Ok((path,)) = call.args::<(ObjectPath,)>() else {
        app.resource_mut::<DBus>()
            .reply_error(call, INVALID_ARGS, "Bad arguments");
        return;
    };
    let client = Client { name, path };
    let known = {
        let p = app.resource::<Prompter>();
        p.waiting.contains(&client) || p.active.as_ref().is_some_and(|a| a.client == client)
    };
    if known {
        app.resource_mut::<DBus>().reply_error(
            call,
            FAILED,
            "Already begun prompting for this prompt callback",
        );
        return;
    }
    tracing::info!("keyring: {} asks to prompt", client.name);
    watch(app, &client.name);
    app.resource_mut::<Prompter>().waiting.push_back(client);
    app.resource_mut::<DBus>().reply(call, &());
    next(app);
}

type PerformArgs = (ObjectPath, String, PropMap, String);

fn perform(app: &mut App, call: &IncomingCall, name: BusName) {
    let Ok((path, kind, changed, exchange)) = call.args::<PerformArgs>() else {
        app.resource_mut::<DBus>()
            .reply_error(call, INVALID_ARGS, "Bad arguments");
        return;
    };
    let client = Client { name, path };
    let refused = {
        let p = app.resource::<Prompter>();
        match &p.active {
            Some(a) if a.client == client && a.showing => Some((
                FAILED,
                "Already performing a prompt for this prompt callback",
            )),
            Some(a) if a.client == client => None,
            _ => Some((FAILED, "Not begun prompting for this prompt callback")),
        }
    };
    if let Some((error, why)) = refused {
        app.resource_mut::<DBus>().reply_error(call, error, why);
        return;
    }
    let Some(kind) = Kind::parse(&kind) else {
        app.resource_mut::<DBus>()
            .reply_error(call, INVALID_ARGS, "Invalid type argument");
        return;
    };
    let shown = {
        let mut p = app.resource_mut::<Prompter>();
        let active = p.active.as_mut().expect("checked above");
        if let Err(e) = active.exchange.receive(&exchange) {
            tracing::warn!("keyring: {}: bad secret exchange: {e:?}", client.name);
            None
        } else {
            active.properties.update(&changed);
            active.showing = true;
            Some(PromptShown {
                id: active.id,
                kind,
                properties: active.properties.clone(),
            })
        }
    };
    let Some(shown) = shown else {
        app.resource_mut::<DBus>().reply_error(
            call,
            INVALID_ARGS,
            "Invalid secret exchange received",
        );
        return;
    };
    app.resource_mut::<DBus>().reply(call, &());
    app.signal(shown);
}

fn stop_call(app: &mut App, call: &IncomingCall, name: BusName) {
    let Ok((path,)) = call.args::<(ObjectPath,)>() else {
        app.resource_mut::<DBus>()
            .reply_error(call, INVALID_ARGS, "Bad arguments");
        return;
    };
    stop(app, &Client { name, path }, true);
    app.resource_mut::<DBus>().reply(call, &());
    next(app);
}

/// The next in line gets the turn, if no one has it: `PromptReady`, with
/// a fresh exchange.
fn next(app: &mut App) {
    let client = {
        let mut p = app.resource_mut::<Prompter>();
        if p.active.is_some() {
            return;
        }
        let Some(client) = p.waiting.pop_front() else {
            return;
        };
        client
    };
    let exchange = match Exchange::new() {
        Ok(exchange) => exchange,
        Err(e) => {
            tracing::error!("keyring: no secret exchange for {}: {e:?}", client.name);
            done(app, &client);
            unwatch_if_gone(app, &client.name);
            return next(app);
        }
    };
    let first = exchange.begin();
    {
        let mut p = app.resource_mut::<Prompter>();
        let id = p.next_id;
        p.next_id += 1;
        p.active = Some(Active {
            client,
            id,
            exchange,
            properties: Properties::default(),
            showing: false,
            ready_call: None,
        });
    }
    send_ready(app, "", PropMap::new(), first);
}

/// `PromptReady(reply, properties, exchange)` to the active client.
fn send_ready(app: &mut App, reply: &str, properties: PropMap, exchange: String) {
    let (bus, client) = {
        let p = app.resource::<Prompter>();
        let Some(active) = &p.active else {
            return;
        };
        (p.bus, active.client.clone())
    };
    let call = MethodCall::new(client.name, client.path, CALLBACK_IFACE, "PromptReady")
        .body(&(reply, properties, exchange));
    let id = {
        let mut dbus = app.resource_mut::<DBus>();
        let Some(mut b) = dbus.bus(bus) else {
            return;
        };
        b.send(call)
    };
    if let Some(active) = app.resource_mut::<Prompter>().active.as_mut() {
        active.ready_call = Some(id);
    }
}

/// A `PromptReady` that failed: the client is gone, or refused. It loses
/// its turn, without `PromptDone`.
fn on_reply(app: &mut App, e: &MethodReply) {
    let client = {
        let mut p = app.resource_mut::<Prompter>();
        let Some(active) = p.active.as_mut().filter(|a| a.ready_call == Some(e.call)) else {
            return;
        };
        active.ready_call = None;
        let Err(error) = &e.result else {
            return;
        };
        tracing::warn!(
            "keyring: {}: PromptReady failed: {error:?}",
            active.client.name
        );
        active.client.clone()
    };
    stop(app, &client, false);
    next(app);
}

/// The user answered: `PromptReady` with it, the password encrypted.
fn on_answer(app: &mut App, e: &PromptAnswered) {
    let sent = {
        let mut p = app.resource_mut::<Prompter>();
        let Some(active) = p.active.as_mut().filter(|a| a.id == e.id && a.showing) else {
            return;
        };
        active.showing = false;
        active.properties.choice_chosen = e.choice_chosen;
        let (reply, secret) = match &e.answer {
            Answer::Password(secret) => ("yes", Some(secret.as_bytes())),
            Answer::Yes => ("yes", None),
            Answer::No => ("no", None),
        };
        let mut changed = PropMap::new();
        if !active.properties.choice_label.is_empty() {
            // Wrapped twice, as gcr's prompter sends every property and
            // its clients unwrap them: a value wrapped once doesn't read
            // there. oo7 reads either.
            let chosen = Value::Variant(Box::new(Value::Bool(e.choice_chosen)));
            changed.insert("choice-chosen".into(), chosen);
        }
        match active.exchange.send(secret) {
            Ok(exchange) => Ok((reply, changed, exchange)),
            Err(error) => Err((active.client.clone(), error)),
        }
    };
    match sent {
        Ok((reply, changed, exchange)) => send_ready(app, reply, changed, exchange),
        Err((client, error)) => {
            tracing::error!(
                "keyring: {}: the answer can't be sent: {error:?}",
                client.name
            );
            stop(app, &client, true);
            next(app);
        }
    }
}

/// `client` stops prompting: its dialog closes, it leaves the line, and
/// with `send_done` it hears `PromptDone`. A client not known is left be.
fn stop(app: &mut App, client: &Client, send_done: bool) {
    let (closed, cancel, bus, found) = {
        let mut p = app.resource_mut::<Prompter>();
        let bus = p.bus;
        if p.active.as_ref().is_some_and(|a| a.client == *client) {
            let active = p.active.take().expect("checked");
            (Some(active.id), active.ready_call, bus, true)
        } else if let Some(i) = p.waiting.iter().position(|c| c == client) {
            p.waiting.remove(i);
            (None, None, bus, true)
        } else {
            (None, None, bus, false)
        }
    };
    if !found {
        return;
    }
    if let Some(call) = cancel
        && let Some(mut b) = app.resource_mut::<DBus>().bus(bus)
    {
        b.cancel(call);
    }
    if let Some(id) = closed {
        tracing::info!("keyring: {} stops prompting", client.name);
        app.signal(PromptClosed { id });
    }
    if send_done {
        done(app, client);
    }
    unwatch_if_gone(app, &client.name);
}

/// `PromptDone` to `client`, its reply not waited for.
fn done(app: &mut App, client: &Client) {
    let bus = app.resource::<Prompter>().bus;
    let call = MethodCall::new(
        client.name.clone(),
        client.path.clone(),
        CALLBACK_IFACE,
        "PromptDone",
    );
    if let Some(mut b) = app.resource_mut::<DBus>().bus(bus) {
        b.send_no_reply(call);
    }
}

fn watch(app: &mut App, name: &BusName) {
    if app
        .resource::<Prompter>()
        .watches
        .iter()
        .any(|(n, _)| n == name)
    {
        return;
    }
    let bus = app.resource::<Prompter>().bus;
    let Some(watch) = app
        .resource_mut::<DBus>()
        .bus(bus)
        .map(|mut b| b.watch_owner(name.clone()))
    else {
        return;
    };
    app.resource_mut::<Prompter>()
        .watches
        .push((name.clone(), watch));
}

/// Stop watching `name` once it has nothing left here.
fn unwatch_if_gone(app: &mut App, name: &BusName) {
    let watch = {
        let mut p = app.resource_mut::<Prompter>();
        let still = p.waiting.iter().any(|c| c.name == *name)
            || p.active.as_ref().is_some_and(|a| a.client.name == *name);
        if still {
            return;
        }
        let Some(i) = p.watches.iter().position(|(n, _)| n == name) else {
            return;
        };
        p.watches.remove(i).1
    };
    let bus = app.resource::<Prompter>().bus;
    if let Some(mut b) = app.resource_mut::<DBus>().bus(bus) {
        b.unwatch_owner(watch);
    }
}

/// A client left the bus: all it asked goes, and the turn passes on.
fn on_owner(app: &mut App, e: &OwnerChanged) {
    if e.owner.is_some() {
        return;
    }
    let clients: Vec<Client> = {
        let p = app.resource::<Prompter>();
        if !p.watches.iter().any(|(_, w)| *w == e.watch) {
            return;
        }
        p.active
            .iter()
            .map(|a| &a.client)
            .chain(p.waiting.iter())
            .filter(|c| c.name == e.name)
            .cloned()
            .collect()
    };
    tracing::info!("keyring: {} left the bus", e.name);
    for client in &clients {
        stop(app, client, false);
    }
    next(app);
}

fn on_name_lost(app: &mut App, e: &NameLost) {
    if e.bus == app.resource::<Prompter>().bus && e.name.as_str() == PROMPTER_NAME {
        tracing::warn!("keyring: another prompter took {PROMPTER_NAME}");
    }
}

/// The bus is gone, and every client with it.
fn on_disconnect(app: &mut App, e: &BusDisconnected) {
    let closed = {
        let mut p = app.resource_mut::<Prompter>();
        if e.bus != p.bus {
            return;
        }
        p.waiting.clear();
        p.watches.clear();
        p.active.take().map(|a| a.id)
    };
    if let Some(id) = closed {
        app.signal(PromptClosed { id });
    }
}

#[cfg(test)]
mod tests;
