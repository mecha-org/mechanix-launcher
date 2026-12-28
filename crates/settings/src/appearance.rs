//! The desktop's appearance settings, mechanix-session's shared
//! `org.mechanix.desktop.theme`: read once for the process, as
//! [`Appearance`].
//!
//! Until mxconfigd serves shared settings, they only ever hold the schema's
//! defaults.

use mecha_wayland::config::mxconfig::{self, Event};
use mecha_wayland::prelude::*;

mxconfig::client!("schemas/org.mechanix.desktop.theme.toml");

pub use theme_settings::ColorScheme;

/// The schema's default `icon_theme`, also used for an empty one.
pub const DEFAULT_ICON_THEME: &str = "Adwaita";

/// The appearance settings, as last read; absent until they open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appearance {
    /// The icon theme's directory name, never empty.
    pub icon_theme: String,
    /// Whether apps should be dark or light. The shell is dark regardless,
    /// for now.
    pub color_scheme: ColorScheme,
}
impl Resource for Appearance {}

impl Appearance {
    fn of(settings: &ThemeSettings) -> Appearance {
        let icon_theme = settings.icon_theme();
        Appearance {
            icon_theme: if icon_theme.is_empty() {
                DEFAULT_ICON_THEME.to_owned()
            } else {
                icon_theme
            },
            color_scheme: settings.color_scheme(),
        }
    }
}

/// Signalled when [`Appearance`] arrives or changes.
pub struct AppearanceChanged;
impl Signal for AppearanceChanged {}

/// Reads [`Appearance`]. Installed once; later installs do nothing.
/// Install after `ConfigModule`; without it, there is no [`Appearance`].
pub struct AppearanceModule;

/// Marks the settings as asked for.
struct Asked;
impl Resource for Asked {}

impl Module for AppearanceModule {
    fn install(self, app: &mut App) {
        if app.has_resource::<Asked>() || !app.has_resource::<Config>() {
            return;
        }
        app.insert_resource(Asked);
        app.system(on_settings);
        app.resource_mut::<Config>().request::<ThemeSettings>();
    }
}

fn on_settings(app: &mut App, ConfigEvent(event): &ConfigEvent<ThemeSettings>) {
    let now = match event {
        Event::Opened(settings) => Appearance::of(settings),
        Event::Changed(_) => Appearance::of(&app.resource::<Client<ThemeSettings>>().0),
        Event::OpenFailed(error) => {
            tracing::warn!("appearance: the theme settings: {error}");
            return;
        }
        _ => return,
    };
    if !app.has_resource::<Appearance>() || *app.resource::<Appearance>() != now {
        app.insert_resource(now);
        app.signal(AppearanceChanged);
    }
}

#[cfg(test)]
mod tests {
    use mecha_wayland::config::mxconfig::Namespace;

    use super::*;

    #[test]
    fn the_icon_theme_default_is_the_schemas() {
        let schema = <ThemeSettings as Namespace>::SCHEMA;
        assert!(schema.contains(&format!("default = \"{DEFAULT_ICON_THEME}\"")));
    }
}
