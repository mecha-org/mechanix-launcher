//! The "Open with" sheet: a bottom sheet listing the chooser's apps.
//!
//! Shown on [`ChooserRequested`], redrawn on [`ChoicesUpdated`], hidden
//! on [`ChooserClosed`] or once answered. Each row shows a choice's
//! name and icon from its desktop entry, the last used app first; tapping one answers with its ID, and ✕ or dragging
//! the sheet down answers cancelled ([`ChooserAnswered`]). The file or
//! link being opened shows under the title.
//!
//! The window is an overlay-layer `prompt` (mx_shell_surface_v1), above
//! every other shell window. Nothing in it is typed, so it takes no
//! keyboard.
//!
//! One system prompt shows at a time ([`prompt_queue`]): asked for while
//! another shows, the chooser waits with the window hidden until
//! [`PromptTurn`]; choices updated meanwhile are kept, and shown then.

use std::path::PathBuf;

use apps::{DesktopApp, IconCache, IconDirs, Registry, RowIcon};
use mecha_wayland::prelude::*;
use prompt_queue::{Owner, PromptTurn};

use super::{ChoicesUpdated, Chooser, ChooserAnswered, ChooserClosed, ChooserRequested};

mod choices;
mod view;

use choices::Choice;
use view::{ChooserSheet, ChooserSheetBuilder};

const NAMESPACE: &str = "app-chooser";

const ALL_SIDES: Anchor = Anchor::from_bits_truncate(
    Anchor::TOP.bits() | Anchor::BOTTOM.bits() | Anchor::LEFT.bits() | Anchor::RIGHT.bits(),
);

/// The header's ✕, and its tap area.
const HEADER_ICON: f32 = 20.0;

#[derive(Clone, Copy)]
struct Icons {
    close: SpriteId,
}
impl Resource for Icons {}

struct Dialog {
    window: NodeId,
    view: Handle<ChooserSheet>,
    /// The chooser shown.
    shown: Option<Chooser>,
    /// Its rows, in order, with their icons.
    rows: Vec<(Choice, RowIcon)>,
    /// Where desktop entries are read from.
    data_dirs: Vec<PathBuf>,
    icon_dirs: IconDirs,
    /// The chooser shown has the prompt's turn: the window shows. Without
    /// it, the chooser waits, hidden.
    turn: bool,
}
impl Resource for Dialog {}

impl Dialog {
    /// The chooser shown, if it is `handle`.
    fn chooser_mut(&mut self, handle: &str) -> Option<&mut Chooser> {
        self.shown.as_mut().filter(|c| c.handle == handle)
    }
}

/// An icon that draws nothing: in place of one that did not load.
const NO_ICON: Bitmap = Bitmap {
    width: 0,
    height: 0,
    format: Format::R8,
    pixels: Vec::new(),
};

/// Spawn the sheet's window, hidden. It finds apps' desktop entries in
/// `data_dirs`, and their icons in `icon_dirs`.
pub(super) fn install(app: &mut App, data_dirs: Vec<PathBuf>, icon_dirs: IconDirs) {
    if app.has_resource::<Dialog>() {
        return;
    }
    let close_icon = {
        let mut atlas = app.resource_mut::<Atlas>();
        atlas
            .insert_svg(assets::icons::CLEAR, HEADER_ICON as u32)
            .unwrap_or_else(|e| {
                // Left blank: ✕ still taps, and the sheet still drags down.
                tracing::error!("portal: the x icon did not load: {e:?}");
                atlas
                    .insert(Class::Icon, &NO_ICON)
                    .expect("an empty icon always inserts")
            })
    };
    app.insert_resource(Icons { close: close_icon });
    if !app.has_resource::<IconCache>() {
        let cache = IconCache::new(&mut app.resource_mut::<Atlas>());
        app.insert_resource(cache);
    }
    let root = app.root();
    let role = Role::Layer(LayerRole {
        layer: Layer::Overlay,
        anchor: ALL_SIDES,
        // Over the zones others reserve: the backdrop dims the status bar.
        exclusive_zone: -1,
        namespace: NAMESPACE.into(),
        keyboard_interactivity: KeyboardInteractivity::None,
        shell_role: Some(ShellRole::Prompt),
    });
    let window = app
        .spawn_with(
            root,
            window()
                .title(NAMESPACE)
                .layout(LayoutStyle::default())
                .clear(Color::TRANSPARENT),
            (role,),
        )
        .id();
    let view = app.spawn(window, ChooserSheetBuilder);
    app.insert_resource(Dialog {
        window,
        view,
        shown: None,
        rows: Vec::new(),
        data_dirs,
        icon_dirs,
        turn: false,
    });
    set_hidden(app, true);
    prompt_queue::install(app);
    app.system(|app, e: &ChooserRequested| {
        app.resource_mut::<Dialog>().shown = Some(e.0.clone());
        if prompt_queue::request(app, Owner::Portal) {
            take_turn(app);
        }
    })
    .system(|app, e: &PromptTurn| {
        if e.0 != Owner::Portal {
            return;
        }
        if app.resource::<Dialog>().shown.is_some() {
            take_turn(app);
        } else {
            prompt_queue::release(app, Owner::Portal);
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
    .system(|app, e: &ChooserAnswered| close(app, &e.handle));
}

/// The chooser waiting has its turn: show it, as it stands now.
fn take_turn(app: &mut App) {
    app.resource_mut::<Dialog>().turn = true;
    set_hidden(app, false);
    refresh(app);
}

/// Hide the chooser `handle`, if it is the one shown.
fn close(app: &mut App, handle: &str) {
    let turn = {
        let mut dialog = app.resource_mut::<Dialog>();
        if dialog.chooser_mut(handle).is_none() {
            return;
        }
        dialog.shown = None;
        dialog.turn
    };
    if turn {
        refresh(app);
        set_hidden(app, true);
        app.resource_mut::<Dialog>().turn = false;
    }
    // Shown, the next prompt's turn; waiting, out of line.
    prompt_queue::release(app, Owner::Portal);
}

/// Read the rows for the chooser shown, then redraw from the [`Dialog`].
/// Only with the turn: a waiting chooser draws nothing.
fn refresh(app: &mut App) {
    if !app.resource::<Dialog>().turn {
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
    let view = app.resource::<Dialog>().view;
    app.emit(Refresh, view);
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

/// Hide or show the sheet's window, keeping its surface.
fn set_hidden(app: &mut App, hidden: bool) {
    if !app.has_resource::<Surfaces>() || !app.has_resource::<Wayland>() {
        return;
    }
    let window = app.resource::<Dialog>().window;
    let (mut surfaces, mut wl) = app.query::<(ResMut<Surfaces>, ResMut<Wayland>)>();
    surfaces.set_hidden(window, hidden, &mut wl);
}

struct Refresh;
impl Event for Refresh {}

#[cfg(test)]
mod tests;
