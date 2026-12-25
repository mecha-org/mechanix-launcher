//! Settings more than one part of the launcher reads: each namespace read
//! once, its values published as a resource with a change signal. Settings
//! only one crate reads stay in that crate.
//!
//! Shared desktop namespaces are mechanix-session's, which installs their
//! schemas; `schemas/` holds copies for the generated clients.

mod appearance;

pub use appearance::{
    Appearance, AppearanceChanged, AppearanceModule, ColorScheme, DEFAULT_ICON_THEME,
};
