//! `org.freedesktop.impl.portal.AppChooser`: the "Open with…" sheet.
//!
//! The frontend has already found the apps that open the file or link,
//! and calls `ChooseApplication` with their desktop IDs when it needs the
//! user to pick one. The answer is the chosen ID; the frontend remembers
//! it and launches the app.
//!
//! - `bus`: the interface, and each call's `Request` object.
//!
//! The bus side raises [`ChooserRequested`], [`ChoicesUpdated`] and
//! [`ChooserClosed`], and takes [`ChooserAnswered`]. Nothing answers yet:
//! the sheet comes in plan step 4.

mod bus;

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
    /// The file's name or the link being opened.
    pub(crate) target: Option<String>,
}

/// The chooser to show: answer it with [`ChooserAnswered`].
#[derive(Debug, Clone)]
// Read by the sheet, from plan step 4.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ChooserRequested(pub(crate) Chooser);
impl Signal for ChooserRequested {}

/// Apps were installed or removed while the chooser `handle` is shown.
#[derive(Debug, Clone)]
// Read by the sheet, from plan step 4.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ChoicesUpdated {
    pub(crate) handle: String,
    pub(crate) choices: Vec<String>,
}
impl Signal for ChoicesUpdated {}

/// The frontend closed the chooser `handle`: hide it, unanswered.
#[derive(Debug, Clone)]
// Read by the sheet, from plan step 4.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ChooserClosed {
    pub(crate) handle: String,
}
impl Signal for ChooserClosed {}

/// The user chose an app for `handle`, or `None` to cancel.
#[derive(Debug, Clone)]
// Sent by the sheet, from plan step 4.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ChooserAnswered {
    pub(crate) handle: String,
    pub(crate) choice: Option<String>,
}
impl Signal for ChooserAnswered {}

/// Serve the interface on `bus`; false if exporting failed.
pub(crate) fn install(app: &mut App, bus: BusId) -> bool {
    bus::install(app, bus)
}
