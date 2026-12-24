//! `org.freedesktop.impl.portal.Settings`: the desktop's settings that apps
//! read through the Settings portal.
//!
//! Only what the desktop sets is served, from its [`Appearance`]:
//! - `icon_theme` as `org.gnome.desktop.interface` `icon-theme`, where GTK
//!   reads it;
//! - `color_scheme` as `org.freedesktop.appearance` `color-scheme`.
//!
//! `mechanix-portals.conf` lists this backend first and GTK's after it: the
//! frontend asks each in turn, so every other key, and these until the
//! settings open, come from GTK's.

use std::collections::HashMap;

use mecha_wayland::prelude::*;
use settings::{Appearance, AppearanceChanged, AppearanceModule, ColorScheme};

use crate::PORTAL_PATH;

const IFACE: &str = "org.freedesktop.impl.portal.Settings";
/// The interface version implemented.
const VERSION: u32 = 2;
const NOT_FOUND: &str = "org.freedesktop.portal.Error.NotFound";

type Namespaces = HashMap<String, HashMap<String, Value>>;

/// A setting as apps see it: namespace, key and value.
type Served = (&'static str, &'static str, Value);

struct Backend {
    bus: BusId,
    export: Option<ExportId>,
    /// What apps are told, as last read; nothing until the settings open.
    served: Vec<Served>,
}
impl Resource for Backend {}

/// What apps are told of `appearance`.
fn served(appearance: &Appearance) -> Vec<Served> {
    let color_scheme = match appearance.color_scheme {
        ColorScheme::NoPreference => 0,
        ColorScheme::PreferDark => 1,
        ColorScheme::PreferLight => 2,
    };
    vec![
        (
            "org.gnome.desktop.interface",
            "icon-theme",
            Value::Str(appearance.icon_theme.clone()),
        ),
        (
            "org.freedesktop.appearance",
            "color-scheme",
            Value::U32(color_scheme),
        ),
    ]
}

/// Export the interface on `bus`; false if that failed.
pub(crate) fn install(app: &mut App, bus: BusId) -> bool {
    if app.has_resource::<Backend>() {
        return app.resource::<Backend>().export.is_some();
    }
    let export = {
        let mut dbus = app.resource_mut::<DBus>();
        let Some(mut b) = dbus.bus(bus) else {
            tracing::error!("portal: the session bus is not connected, no settings");
            return false;
        };
        let spec = InterfaceSpec::new(IFACE)
            .method("ReadAll", "as", "a{sa{sv}}")
            .method("Read", "ss", "v")
            .signal("SettingChanged", "ssv")
            .property("version", "u", Access::Read, Value::U32(VERSION));
        b.export(PORTAL_PATH, spec)
            .inspect_err(|e| tracing::error!("portal: exporting Settings: {e:?}"))
            .ok()
    };
    app.insert_resource(Backend {
        bus,
        export,
        served: Vec::new(),
    });
    app.add_module(AppearanceModule);
    app.system(on_call)
        .system(|app: &mut App, _: &AppearanceChanged| serve_appearance(app));
    if app.has_resource::<Appearance>() {
        serve_appearance(app);
    }
    export.is_some()
}

/// What this backend serves, in the namespaces `patterns` match.
fn settings(app: &App, patterns: &[String]) -> Namespaces {
    let mut all = Namespaces::new();
    for (namespace, key, value) in &app.resource::<Backend>().served {
        if matches(patterns, namespace) {
            all.entry(namespace.to_string())
                .or_default()
                .insert(key.to_string(), value.clone());
        }
    }
    all
}

/// Whether `namespace` is asked for: by name, by a trailing `*` glob (as
/// `org.gnome.*`), or by an empty list or an empty pattern, which match all.
fn matches(patterns: &[String], namespace: &str) -> bool {
    patterns.is_empty()
        || patterns.iter().any(|p| match p.strip_suffix('*') {
            _ if p.is_empty() => true,
            Some(prefix) => namespace.starts_with(prefix),
            None => p == namespace,
        })
}

fn on_call(app: &mut App, e: &MethodCallReceived) {
    if app.resource::<Backend>().export != Some(e.export) {
        return;
    }
    match e.call.member().as_str() {
        "ReadAll" => {
            let patterns = e.call.args::<(Vec<String>,)>().map(|(p,)| p);
            let all = settings(app, &patterns.unwrap_or_default());
            app.resource_mut::<DBus>().reply(&e.call, &(all,));
        }
        "Read" => {
            let value = e
                .call
                .args::<(String, String)>()
                .ok()
                .and_then(|(ns, key)| {
                    let served = &app.resource::<Backend>().served;
                    served
                        .iter()
                        .find(|(n, k, _)| *n == ns && *k == key)
                        .map(|(.., v)| v.clone())
                });
            let mut dbus = app.resource_mut::<DBus>();
            match value {
                Some(value) => dbus.reply(&e.call, &(value,)),
                None => dbus.reply_error(&e.call, NOT_FOUND, "Requested setting not found"),
            }
        }
        _ => {}
    }
}

fn serve_appearance(app: &mut App) {
    let now = served(app.resource::<Appearance>());
    serve(app, now);
}

/// Serve `now`, telling apps of each value that changed.
fn serve(app: &mut App, now: Vec<Served>) {
    let (bus, changed) = {
        let mut backend = app.resource_mut::<Backend>();
        let opening = backend.served.is_empty();
        let changed: Vec<Served> = now
            .iter()
            .filter(|s| !opening && !backend.served.contains(s))
            .cloned()
            .collect();
        backend.served = now;
        (backend.bus, changed)
    };
    if changed.is_empty() || app.resource::<Backend>().export.is_none() {
        return;
    }
    if let Some(mut b) = app.resource_mut::<DBus>().bus(bus) {
        for (namespace, key, value) in changed {
            b.emit_signal(
                PORTAL_PATH,
                IFACE,
                "SettingChanged",
                &(namespace, key, value),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use dbus::Body;
    use dbus::fake::{FakeBus, UNIQUE};

    use super::*;

    const INTERFACE: &str = "org.gnome.desktop.interface";
    const APPEARANCE: &str = "org.freedesktop.appearance";

    /// The settings as opened, with icon theme `theme`.
    fn settings(theme: &str) -> Vec<Served> {
        vec![
            (INTERFACE, "icon-theme", Value::Str(theme.into())),
            (APPEARANCE, "color-scheme", Value::U32(1)),
        ]
    }

    /// The backend, its settings opened.
    fn backend() -> FakeBus {
        let mut bus = FakeBus::new();
        assert!(install(&mut bus.app, BusId::Session));
        serve(&mut bus.app, settings("Adwaita"));
        bus.turn();
        bus.received();
        bus
    }

    fn call(bus: &mut FakeBus, member: &'static str, body: &impl Body) -> Message {
        let serial = bus.send(
            Message::method_call(PORTAL_PATH, member)
                .with_interface(IFACE)
                .with_destination(UNIQUE)
                .with_sender(":1.9")
                .with_body(body),
        );
        bus.turn();
        bus.received()
            .into_iter()
            .find(|m| m.reply_serial() == Some(serial))
            .expect("an answer")
    }

    fn read_all(bus: &mut FakeBus, patterns: &[&str]) -> Namespaces {
        let patterns: Vec<String> = patterns.iter().map(|p| p.to_string()).collect();
        call(bus, "ReadAll", &(patterns,))
            .body::<(Namespaces,)>()
            .expect("a{sa{sv}}")
            .0
    }

    fn keys(all: &Namespaces) -> Vec<(&str, &str)> {
        let mut keys: Vec<_> = all
            .iter()
            .flat_map(|(ns, keys)| keys.keys().map(move |k| (ns.as_str(), k.as_str())))
            .collect();
        keys.sort();
        keys
    }

    #[test]
    fn read_all_serves_what_the_patterns_match() {
        let mut bus = backend();
        let both = [(APPEARANCE, "color-scheme"), (INTERFACE, "icon-theme")];
        for patterns in [&[][..], &[""], &["org.*"]] {
            assert_eq!(keys(&read_all(&mut bus, patterns)), both);
        }
        assert_eq!(
            keys(&read_all(&mut bus, &["org.gnome.*"])),
            [(INTERFACE, "icon-theme")]
        );
        assert!(read_all(&mut bus, &["org.kde.kdeglobals"]).is_empty());
    }

    #[test]
    fn read_answers_ours_and_nothing_else() {
        let mut bus = backend();
        let found = call(&mut bus, "Read", &(INTERFACE, "icon-theme"));
        assert_eq!(
            found.body::<(Value,)>().unwrap().0,
            Value::Str("Adwaita".into())
        );
        let found = call(&mut bus, "Read", &(APPEARANCE, "color-scheme"));
        assert_eq!(found.body::<(Value,)>().unwrap().0, Value::U32(1));
        // GTK's backend, after this one, answers the rest.
        let missing = call(&mut bus, "Read", &(INTERFACE, "color-scheme"));
        assert_eq!(missing.error_name().map(|n| n.as_str()), Some(NOT_FOUND));
    }

    #[test]
    fn nothing_is_served_before_the_settings_open() {
        let mut bus = FakeBus::new();
        assert!(install(&mut bus.app, BusId::Session));
        bus.turn();
        bus.received();
        assert!(read_all(&mut bus, &[]).is_empty());
    }

    #[test]
    fn a_change_is_announced_once() {
        let mut bus = backend();
        let changed = |bus: &mut FakeBus| -> Vec<(String, String, Value)> {
            bus.received()
                .iter()
                .filter(|m| m.member().is_some_and(|n| n.as_str() == "SettingChanged"))
                .map(|m| m.body::<(String, String, Value)>().unwrap())
                .collect()
        };
        // The same values again say nothing.
        serve(&mut bus.app, settings("Adwaita"));
        bus.turn();
        assert!(changed(&mut bus).is_empty());
        serve(&mut bus.app, settings("breeze"));
        bus.turn();
        assert_eq!(
            changed(&mut bus),
            [(
                INTERFACE.to_owned(),
                "icon-theme".to_owned(),
                Value::Str("breeze".into())
            )]
        );
    }

    #[test]
    fn color_schemes_are_the_portals_numbers() {
        let number = |color_scheme| {
            let appearance = Appearance {
                icon_theme: "Adwaita".into(),
                color_scheme,
            };
            served(&appearance)[1].2.clone()
        };
        assert_eq!(number(ColorScheme::NoPreference), Value::U32(0));
        assert_eq!(number(ColorScheme::PreferDark), Value::U32(1));
        assert_eq!(number(ColorScheme::PreferLight), Value::U32(2));
    }
}
