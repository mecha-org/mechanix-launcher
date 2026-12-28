//! App icons come from the toolkit's icon themes ([`mecha_wayland::icons`]).
//! This keeps them on the theme the shared settings name, rereads it when
//! apps are installed, and draws the generic app glyph for an icon that
//! can't be found.

use std::path::PathBuf;

use mecha_wayland::icons::{self, IconsModule};
use mecha_wayland::prelude::*;

use crate::InstalledChanged;
use settings::{Appearance, AppearanceChanged, AppearanceModule, DEFAULT_ICON_THEME};

/// The toolkit's [`IconsModule`] for app icons, on the theme [`Appearance`]
/// names, reread when apps are installed. Installed once; later installs do
/// nothing. Install after the `Atlas`, and after `ConfigModule` for the
/// settings.
pub struct IconThemeModule {
    pub data_dirs: Vec<PathBuf>,
}

impl IconThemeModule {
    /// For the data dirs of the environment.
    pub fn from_env() -> IconThemeModule {
        IconThemeModule {
            data_dirs: crate::host_data_dirs(),
        }
    }
}

/// Marks the app icon systems as installed.
struct Installed;
impl Resource for Installed {}

impl Module for IconThemeModule {
    fn install(self, app: &mut App) {
        if app.has_resource::<Installed>() {
            return;
        }
        app.insert_resource(Installed);
        app.add_module(IconsModule {
            data_dirs: self.data_dirs,
            theme: DEFAULT_ICON_THEME.into(),
            fallback: assets::icons::APP,
        });
        app.add_module(AppearanceModule);
        app.system(|app: &mut App, _: &InstalledChanged| icons::reload_if_changed(app))
            .system(|app: &mut App, _: &AppearanceChanged| {
                let name = app.resource::<Appearance>().icon_theme.clone();
                icons::set_theme(app, &name);
            });
    }
}
