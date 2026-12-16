//! `org.freedesktop.impl.portal.AppChooser`: the "Open with…" sheet.
//!
//! The frontend has already found the apps that open the file or link,
//! and calls `ChooseApplication` with their desktop IDs when it needs the
//! user to pick one. The answer is the chosen ID; the frontend remembers
//! it and launches the app.
//!
//! - `bus`: the interface, and each call's `Request` object;
//! - `dialog`: the "Open with" sheet.
//!
//! The bus side raises [`ChooserRequested`], [`ChoicesUpdated`] and
//! [`ChooserClosed`]; the sheet shows them, and answers with
//! [`ChooserAnswered`].

mod bus;
mod dialog;

use mecha_wayland::prelude::*;

/// One `ChooseApplication`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Chooser {
    /// The call's `Request` object path: names it until answered.
    pub(crate) handle: String,
    /// The asking app's ID; empty for one outside a sandbox.
    pub(crate) app_id: String,
    /// Desktop IDs without `.desktop`, as the frontend ranked them.
    pub(crate) choices: Vec<String>,
    /// The app chosen last time for this content type.
    pub(crate) last_choice: Option<String>,
    /// The MIME type, e.g. `image/png`.
    pub(crate) content_type: Option<String>,
    /// The name of the file being opened.
    pub(crate) filename: Option<String>,
    /// What is being opened: a link, or a `file://` URI.
    pub(crate) uri: Option<String>,
}

/// The chooser to show: answer it with [`ChooserAnswered`].
#[derive(Debug, Clone)]
pub(crate) struct ChooserRequested(pub(crate) Chooser);
impl Signal for ChooserRequested {}

/// Apps were installed or removed while the chooser `handle` is shown.
#[derive(Debug, Clone)]
pub(crate) struct ChoicesUpdated {
    pub(crate) handle: String,
    pub(crate) choices: Vec<String>,
}
impl Signal for ChoicesUpdated {}

/// The frontend closed the chooser `handle`: hide it, unanswered.
#[derive(Debug, Clone)]
pub(crate) struct ChooserClosed {
    pub(crate) handle: String,
}
impl Signal for ChooserClosed {}

/// The user chose an app for `handle`, or `None` to cancel.
#[derive(Debug, Clone)]
pub(crate) struct ChooserAnswered {
    pub(crate) handle: String,
    pub(crate) choice: Option<String>,
}
impl Signal for ChooserAnswered {}

/// Serve the interface on `bus`, and spawn the sheet; false if
/// exporting failed.
pub(crate) fn install(app: &mut App, bus: BusId) -> bool {
    if !bus::install(app, bus) {
        return false;
    }
    let (data_dirs, icon_dirs) = apps::host_sources();
    dialog::install(app, data_dirs, icon_dirs);
    true
}
