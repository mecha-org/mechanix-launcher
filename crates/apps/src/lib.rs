//! Installed apps (freedesktop desktop entries, their icons from the
//! toolkit's icon themes), the registry of running apps, and starting
//! apps: the placeholder screen they start under, and the engine that
//! starts them.

mod entries;
mod icons;
mod launches;
mod open;
pub mod placeholder;
mod registry;
pub mod starting;
mod units;
mod watch;

use std::path::PathBuf;

pub use entries::{DesktopApp, EntryEnv, data_dirs, scan};
pub use icons::IconThemeModule;
pub use launches::{Launch, LaunchId, Launches, LaunchesChanged, ShowLaunch, StopLaunch};
pub use open::{Open, bring_forward, open};
pub use placeholder::LaunchPlaceholder;
pub use registry::{
    AppKey, InstalledChanged, Registry, RegistryChanged, RegistryModule, RunningApp, group,
    match_entry,
};
pub use units::{app_unit, escape_unit, unit_app_id, unit_of};

/// The XDG data dirs from the environment: where the launcher finds apps
/// and icons.
pub fn host_data_dirs() -> Vec<PathBuf> {
    data_dirs(|k| std::env::var(k).ok())
}
