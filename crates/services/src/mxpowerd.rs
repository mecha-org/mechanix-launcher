//! The shell's client of mxpowerd (`org.mechanix.Power`): who keeps the
//! device awake, [`KeepAwake`], whose changes are [`OnChanged<KeepAwake>`],
//! and the power menu it asks for.
//!
//! - mxpowerd's `KeepAwake` property is [`KeepAwake::user`], the user's
//!   toggle in quick settings; [`SetKeepAwake`] sets it.
//! - Its `Holders`, the apps' inhibits, are [`KeepAwake::apps`], grouped
//!   by app and kind.
//! - Its `PowerMenuRequested` (the power key held) arrives as
//!   [`PowerMenuRequested`].
//!
//! The holds themselves (`org.freedesktop.ScreenSaver`,
//! `org.freedesktop.PowerManagement.Inhibit`) are mxpowerd's. Without it,
//! nobody holds anything and the toggle does nothing (logged). Its
//! properties are read whenever it starts, and forgotten when it stops.

use mecha_wayland::prelude::*;

const POWER: &str = "org.mechanix.Power";
const PATH: &str = "/org/mechanix/Power";
const INTERFACE: &str = "org.mechanix.Power";

/// Who keeps the device awake.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeepAwake {
    /// The user keeps the screen on, from quick settings.
    pub user: bool,
    /// The apps holding inhibits, in the order they first asked.
    pub apps: Vec<AppHold>,
}
impl Resource for KeepAwake {}

/// What an app keeps awake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldKind {
    /// The screen stays on.
    Screen,
    /// The system keeps running; the screen may go off.
    System,
}

/// One app keeping the device awake: its inhibits of one kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppHold {
    pub kind: HoldKind,
    /// The name it gave.
    pub app: String,
    /// The reasons it gave, one per inhibit, in order.
    pub reasons: Vec<String>,
}

/// Keep the screen awake for the user (`true`), or stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetKeepAwake(pub bool);
impl Signal for SetKeepAwake {}

/// The power key was held: show the power menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerMenuRequested;
impl Signal for PowerMenuRequested {}

struct Power {
    properties: MatchId,
    menu: MatchId,
    /// Who owns mxpowerd's name: read when it starts, forgotten when it
    /// stops.
    owner: OwnerWatch,
    read: Option<CallId>,
    /// Setting `KeepAwake`, for its failure to be logged.
    write: Option<CallId>,
}
impl Resource for Power {}

/// Install after `RingModule` and `DBusModule::new().session()`.
pub struct MxpowerdModule;

impl Module for MxpowerdModule {
    fn install(self, app: &mut App) {
        if app.has_resource::<Power>() {
            return;
        }
        let power = {
            let mut dbus = app.resource_mut::<DBus>();
            let mut bus = dbus.session();
            let properties = bus.watch_properties(POWER, PATH, INTERFACE);
            let menu = bus.add_match(
                MatchRule::signal()
                    .sender(POWER)
                    .path(PATH)
                    .interface(INTERFACE)
                    .member("PowerMenuRequested"),
            );
            let owner = bus.watch_owner(POWER);
            Power {
                properties,
                menu,
                owner,
                read: None,
                write: None,
            }
        };
        app.init_resource::<KeepAwake>();
        app.insert_resource(power);
        app.system(on_signal)
            .system(on_reply)
            .system(on_owner)
            .system(|app, e: &SetKeepAwake| {
                let call = app
                    .resource_mut::<DBus>()
                    .session()
                    .object(POWER, PATH)
                    .set_property(INTERFACE, "KeepAwake", Value::Bool(e.0));
                app.resource_mut::<Power>().write = Some(call);
            });
    }
}

/// mxpowerd started (its first answer included): read it. Stopped:
/// nobody holds anything any more.
fn on_owner(app: &mut App, e: &OwnerChanged) {
    if e.watch != app.resource::<Power>().owner {
        return;
    }
    if e.owner.is_some() {
        read(app);
    } else if *app.resource::<KeepAwake>() != KeepAwake::default() {
        *app.resource_mut::<KeepAwake>() = KeepAwake::default();
    }
}

fn read(app: &mut App) {
    let call = app
        .resource_mut::<DBus>()
        .session()
        .object(POWER, PATH)
        .get_all(INTERFACE);
    app.resource_mut::<Power>().read = Some(call);
}

/// Take what `properties` says, if it says anything about us.
fn update(app: &mut App, properties: &PropMap) {
    let mut keep_awake = app.resource::<KeepAwake>().clone();
    if let Some(Ok(user)) = properties.get_as::<bool>("KeepAwake") {
        keep_awake.user = user;
    }
    if let Some(Ok(holders)) = properties.get_as::<Vec<(String, String, String)>>("Holders") {
        keep_awake.apps = group(holders);
    }
    if *app.resource::<KeepAwake>() != keep_awake {
        *app.resource_mut::<KeepAwake>() = keep_awake;
    }
}

/// mxpowerd's holders, (kind, app, reason) each, grouped by app and kind
/// in the order they first asked.
fn group(holders: Vec<(String, String, String)>) -> Vec<AppHold> {
    let mut apps: Vec<AppHold> = Vec::new();
    for (kind, name, reason) in holders {
        let kind = if kind == "system" {
            HoldKind::System
        } else {
            HoldKind::Screen
        };
        match apps.iter_mut().find(|h| h.kind == kind && h.app == name) {
            Some(h) => h.reasons.push(reason),
            None => apps.push(AppHold {
                kind,
                app: name,
                reasons: vec![reason],
            }),
        }
    }
    apps
}

fn on_reply(app: &mut App, e: &MethodReply) {
    if app.resource::<Power>().write == Some(e.call) {
        app.resource_mut::<Power>().write = None;
        if let Err(error) = &e.result {
            eprintln!("[mxpowerd] setting KeepAwake: {error:?}");
        }
        return;
    }
    if app.resource::<Power>().read != Some(e.call) {
        return;
    }
    app.resource_mut::<Power>().read = None;
    match e.result.as_ref().map(|msg| msg.body::<(PropMap,)>()) {
        Ok(Ok((properties,))) => update(app, &properties),
        Ok(Err(error)) => eprintln!("[mxpowerd] its properties: {error:?}"),
        Err(error) => eprintln!("[mxpowerd] reading it: {error:?}"),
    }
}

fn on_signal(app: &mut App, e: &SignalReceived) {
    if e.bus != BusId::Session {
        return;
    }
    let (properties, menu) = {
        let power = app.resource::<Power>();
        (power.properties, power.menu)
    };
    if e.matches.contains(&menu) {
        app.signal(PowerMenuRequested);
    } else if e.matches.contains(&properties)
        && let Ok((_, changed, _)) = PropertiesChanged::parse(&e.msg)
    {
        update(app, &changed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holder(kind: &str, app: &str, reason: &str) -> (String, String, String) {
        (kind.into(), app.into(), reason.into())
    }

    #[test]
    fn holders_are_grouped_by_app_and_kind() {
        let apps = group(vec![
            holder("screen", "mpv", "Playing"),
            holder("system", "qbittorrent", "Downloading"),
            holder("screen", "mpv", "Fullscreen"),
            holder("system", "mpv", "Audio"),
        ]);
        let shown: Vec<(HoldKind, &str, Vec<&str>)> = apps
            .iter()
            .map(|h| {
                (
                    h.kind,
                    h.app.as_str(),
                    h.reasons.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (HoldKind::Screen, "mpv", vec!["Playing", "Fullscreen"]),
                (HoldKind::System, "qbittorrent", vec!["Downloading"]),
                (HoldKind::System, "mpv", vec!["Audio"]),
            ]
        );
    }
}
