//! The "Open with" sheet: a [`PickerSheet`] listing the chooser's apps.
//!
//! Shown on [`ChooserRequested`], redrawn on [`ChoicesUpdated`], hidden
//! on [`ChooserClosed`] or once answered. The file or link being opened
//! shows under the title (see [`subject`]). Each row shows a choice's
//! name and icon from its desktop entry, the last used app first and
//! selected; a tap selects a row, OPEN answers with the selected app's ID,
//! and ✕ or CANCEL answers cancelled ([`ChooserAnswered`]): the scrim and
//! dragging the sheet down do nothing.
//!
//! It is a shell [`prompt`]. Nothing in it is typed, so it takes no
//! keyboard. Asked for while another prompt shows, the chooser waits,
//! hidden, until [`PromptTurn`]; choices updated meanwhile are kept, and
//! shown then.

use std::path::PathBuf;

use apps::{DesktopApp, IconCache, IconDirs, Registry, RowIcon};
use mecha_wayland::prelude::*;
use prompt::picker::{
    ClosePicker, OpenPicker, PickerClosed, PickerIcon, PickerItem, PickerSelected, PickerSheet,
    PickerSheetBuilder, PickerSubject,
};
use prompt::{Owner, PromptTurn};

use super::{ChoicesUpdated, Chooser, ChooserAnswered, ChooserClosed, ChooserRequested};

mod choices;
mod subject;

use choices::Choice;
use subject::Glyphs;

const NAMESPACE: &str = "app-chooser";

/// The header's ✕, and its tap area.
const HEADER_ICON: f32 = 20.0;
/// The rows' radios, at device size.
const RADIO_SIZE: u32 = 24;

const EMPTY: &str = "No installed app can open this";

struct Dialog {
    view: Handle<PickerSheet>,
    /// The chooser shown.
    shown: Option<Chooser>,
    /// What it opens, read once when it is asked for.
    subject: Option<PickerSubject>,
    /// Its rows, in order, with their icons.
    rows: Vec<(Choice, RowIcon)>,
    /// The shown chooser's picker tag: bumped per chooser, so a stale
    /// picker's answer or close cannot answer the wrong chooser.
    generation: u32,
    /// Where desktop entries and file type names are read from.
    data_dirs: Vec<PathBuf>,
    icon_dirs: IconDirs,
    glyphs: Glyphs,
}
impl Resource for Dialog {}

impl Dialog {
    /// The chooser shown, if it is `handle`.
    fn chooser_mut(&mut self, handle: &str) -> Option<&mut Chooser> {
        self.shown.as_mut().filter(|c| c.handle == handle)
    }
}

/// Spawn the sheet's window, hidden. It finds apps' desktop entries in
/// `data_dirs`, and their icons in `icon_dirs`.
pub(super) fn install(app: &mut App, data_dirs: Vec<PathBuf>, icon_dirs: IconDirs) {
    if app.has_resource::<Dialog>() {
        return;
    }
    // Left blank if they don't load: ✕ still taps, and the sheet still
    // drags down.
    let (close_icon, radio_selected_icon, radio_unselected_icon, glyphs) = {
        let mut atlas = app.resource_mut::<Atlas>();
        (
            prompt::icon(&mut atlas, assets::icons::CLEAR, HEADER_ICON as u32, "x"),
            prompt::icon(&mut atlas, assets::icons::RADIO, RADIO_SIZE, "radio"),
            prompt::icon(
                &mut atlas,
                assets::icons::RADIO_UNSELECTED,
                RADIO_SIZE,
                "radio-unselected",
            ),
            Glyphs::load(&mut atlas),
        )
    };
    if !app.has_resource::<IconCache>() {
        let cache = IconCache::new(&mut app.resource_mut::<Atlas>());
        app.insert_resource(cache);
    }
    let window = prompt::spawn(app, Owner::Portal, NAMESPACE, false);
    let view = app.spawn(
        window,
        PickerSheetBuilder::new(close_icon, radio_selected_icon, radio_unselected_icon)
            .dismissable(false)
            .confirm("CANCEL", "OPEN")
            .full_height(),
    );
    app.insert_resource(Dialog {
        view,
        shown: None,
        subject: None,
        rows: Vec::new(),
        generation: 0,
        data_dirs,
        icon_dirs,
        glyphs,
    });
    app.system(|app, e: &ChooserRequested| {
        {
            let mut dialog = app.resource_mut::<Dialog>();
            dialog.subject = subject::subject(&e.0, &dialog.data_dirs, dialog.glyphs);
            dialog.shown = Some(e.0.clone());
            dialog.generation += 1;
        }
        if prompt::ask(app, Owner::Portal) {
            refresh(app);
        }
    })
    .system(|app, e: &PromptTurn| {
        if e.0 == Owner::Portal {
            refresh(app);
        }
    })
    .system(|app, e: &ChoicesUpdated| {
        let shown = {
            let mut dialog = app.resource_mut::<Dialog>();
            dialog
                .chooser_mut(&e.handle)
                .map(|c| c.choices = e.choices.clone())
                .is_some()
        };
        if shown {
            refresh(app);
        }
    })
    .system(|app, e: &ChooserClosed| close(app, &e.handle))
    .system(|app, e: &ChooserAnswered| close(app, &e.handle))
    .system(|app, e: &Emitted<PickerSelected>| {
        let choice = {
            let dialog = app.resource::<Dialog>();
            if dialog.shown.is_none()
                || e.event.tag != dialog.generation
                || !e.targets.contains(&dialog.view.id())
            {
                return;
            }
            dialog
                .rows
                .get(e.event.index)
                .map(|(choice, _)| choice.id.clone())
        };
        answer(app, choice);
    })
    .system(|app, e: &Emitted<PickerClosed>| {
        let current = {
            let dialog = app.resource::<Dialog>();
            dialog.shown.is_some()
                && e.event.tag == dialog.generation
                && e.targets.contains(&dialog.view.id())
        };
        if current {
            answer(app, None);
        }
    });
}

/// Answer the chooser shown with `choice`, or `None` to cancel. The
/// `ChooserAnswered` system hides it.
fn answer(app: &mut App, choice: Option<String>) {
    let Some(handle) = app
        .resource::<Dialog>()
        .shown
        .as_ref()
        .map(|c| c.handle.clone())
    else {
        return;
    };
    app.signal(ChooserAnswered { handle, choice });
}

/// Hide the chooser `handle`, if it is the one shown.
fn close(app: &mut App, handle: &str) {
    let view = {
        let mut dialog = app.resource_mut::<Dialog>();
        if dialog.chooser_mut(handle).is_none() {
            return;
        }
        dialog.shown = None;
        dialog.subject = None;
        dialog.view
    };
    app.emit(ClosePicker, view);
    prompt::close(app, Owner::Portal);
}

/// Read the rows for the chooser shown, then show them in the picker.
/// Only with the turn: a waiting chooser draws nothing.
fn refresh(app: &mut App) {
    if !prompt::has_turn(app, Owner::Portal) {
        return;
    }
    let entries = {
        let dialog = app.resource::<Dialog>();
        dialog
            .shown
            .as_ref()
            .map(|chooser| entries(app, chooser, &dialog.data_dirs))
    };
    let rows = {
        let (dialog, mut atlas, mut cache) =
            app.query::<(Res<Dialog>, ResMut<Atlas>, ResMut<IconCache>)>();
        match (&dialog.shown, entries) {
            (Some(chooser), Some(entries)) => choices::choices(chooser, &entries)
                .into_iter()
                .map(|c| {
                    let file = c.icon.as_deref().and_then(|i| dialog.icon_dirs.find(i));
                    let icon = cache.get(&mut atlas, file.as_ref());
                    (c, icon)
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    app.resource_mut::<Dialog>().rows = rows;
    let (view, generation, subject, shown) = {
        let dialog = app.resource::<Dialog>();
        let shown = dialog.shown.is_some();
        (
            dialog.view,
            dialog.generation,
            dialog.subject.clone(),
            shown,
        )
    };
    if !shown {
        app.emit(ClosePicker, view);
        return;
    }
    let items = app
        .resource::<Dialog>()
        .rows
        .iter()
        .map(|(choice, icon)| {
            let icon = match icon {
                RowIcon::Image(sprite) => PickerIcon::Image(*sprite),
                RowIcon::Glyph(sprite) => PickerIcon::Glyph(*sprite),
            };
            PickerItem::new(choice.name.clone())
                .icon(icon)
                .selected(choice.last_used)
        })
        .collect();
    app.emit(
        OpenPicker {
            tag: generation,
            title: "Open with".into(),
            subject,
            empty: Some(EMPTY.into()),
            items,
        },
        view,
    );
}

/// The desktop entries of `chooser`'s choices: from the launcher's
/// [`Registry`], which already holds them, so drawing reads no files.
/// Read from `data_dirs` instead when a choice is missing from it, as for
/// an app installed since the registry last looked.
fn entries(app: &App, chooser: &Chooser, data_dirs: &[PathBuf]) -> Vec<DesktopApp> {
    let is = |e: &DesktopApp, id: &str| e.id.strip_suffix(".desktop") == Some(id);
    if app.has_resource::<Registry>() {
        let found: Vec<DesktopApp> = app
            .resource::<Registry>()
            .entries()
            .iter()
            .filter(|e| chooser.choices.iter().any(|c| is(e, c)))
            .cloned()
            .collect();
        if chooser
            .choices
            .iter()
            .all(|c| found.iter().any(|e| is(e, c)))
        {
            return found;
        }
    }
    apps::scan(data_dirs)
}

#[cfg(test)]
mod tests;
