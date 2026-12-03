//! The "Open with" sheet: a bottom sheet listing the chooser's apps.
//!
//! Shown on [`ChooserRequested`], redrawn on [`ChoicesUpdated`], hidden
//! on [`ChooserClosed`] or once answered. Each row shows a choice's
//! name and icon from its desktop entry, read afresh each time, the last
//! used app first; tapping one answers with its ID, and ✕ or dragging
//! the sheet down answers cancelled ([`ChooserAnswered`]). The file or
//! link being opened shows under the title.
//!
//! The window is an overlay-layer `prompt` (mx_shell_surface_v1), above
//! every other shell window. Nothing in it is typed, so it takes no
//! keyboard.

use std::path::PathBuf;

use apps::{IconCache, IconDirs, RowIcon};
use mecha_wayland::prelude::*;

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
    });
    set_hidden(app, true);
    app.system(|app, e: &ChooserRequested| {
        app.resource_mut::<Dialog>().shown = Some(e.0.clone());
        set_hidden(app, false);
        refresh(app);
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

/// Hide the chooser `handle`, if it is the one shown.
fn close(app: &mut App, handle: &str) {
    {
        let mut dialog = app.resource_mut::<Dialog>();
        if dialog.chooser_mut(handle).is_none() {
            return;
        }
        dialog.shown = None;
    }
    refresh(app);
    set_hidden(app, true);
}

/// Read the rows for the chooser shown, then redraw from the [`Dialog`].
fn refresh(app: &mut App) {
    let rows = {
        let (dialog, mut atlas, mut cache) =
            app.query::<(Res<Dialog>, ResMut<Atlas>, ResMut<IconCache>)>();
        match &dialog.shown {
            // Scanned each time: an app installed meanwhile is found.
            Some(chooser) => choices::choices(chooser, &apps::scan(&dialog.data_dirs))
                .into_iter()
                .map(|c| {
                    let file = c.icon.as_deref().and_then(|i| dialog.icon_dirs.find(i));
                    let icon = cache.get(&mut atlas, file.as_ref());
                    (c, icon)
                })
                .collect(),
            None => Vec::new(),
        }
    };
    app.resource_mut::<Dialog>().rows = rows;
    let view = app.resource::<Dialog>().view;
    app.emit(Refresh, view);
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
