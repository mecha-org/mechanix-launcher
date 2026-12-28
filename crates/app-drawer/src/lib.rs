//! The app drawer: every installed app the lists show (the
//! [`Registry`](apps::Registry)'s listed entries) in one searchable,
//! scrolling list that launches on tap.

mod drawer;
mod rank;
mod row;
mod search_bar;

use std::rc::Rc;

use mecha_wayland::prelude::*;
use screen::Screen;

use apps::{DesktopApp, LaunchId};
use drawer::DrawerBuilder;

/// The drawer's two faces, Regular and Light Geist Mono, for the host's
/// `FontBook`.
pub use assets::fonts::{GEIST_MONO, GEIST_MONO_BOLD, GEIST_MONO_LIGHT};

/// Starts an app, for its launch.
type Launcher = Rc<dyn Fn(&mut App, &DesktopApp, LaunchId)>;

/// Brings a running app's window to the front.
type Activator = Rc<dyn Fn(&mut App, ToplevelId)>;

/// The drawer screen. Its window must have the drawer's `Atlas` and
/// `FontBook` (Regular and Light Geist Mono) in place before it is built.
/// Its apps are the [`Registry`](apps::Registry)'s listed entries; without
/// a registry it lists none. Their icons come from the
/// [`IconTheme`](mecha_wayland::icons::IconTheme), the environment's unless one is in
/// place first.
pub struct AppDrawer {
    launcher: Launcher,
    activator: Activator,
}

impl AppDrawer {
    /// Launches each app as a systemd user service of its own.
    pub fn new() -> AppDrawer {
        AppDrawer {
            launcher: Rc::new(apps::starting::start),
            activator: Rc::new(drawer::activate_toplevel),
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn launcher(
        mut self,
        f: impl Fn(&mut App, &DesktopApp, LaunchId) + 'static,
    ) -> AppDrawer {
        self.launcher = Rc::new(f);
        self
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn activator(mut self, f: impl Fn(&mut App, ToplevelId) + 'static) -> AppDrawer {
        self.activator = Rc::new(f);
        self
    }
}

impl Default for AppDrawer {
    fn default() -> Self {
        AppDrawer::new()
    }
}

impl Screen for AppDrawer {
    fn build(&self, app: &mut App, parent: NodeId) -> NodeId {
        drawer::install(app, self.activator.clone(), self.launcher.clone());
        let apps = drawer::listed(app);
        app.spawn(parent, DrawerBuilder { apps }).id()
    }
}
