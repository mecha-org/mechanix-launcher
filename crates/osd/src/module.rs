use mecha_pulseaudio::VolumeState;
use mecha_wayland::prelude::*;

use crate::osd::{Osd, OsdBuilder, OsdHidden};
use crate::osd_signal::{OsdKind, ShowOsd, on_key};

const NAMESPACE: &str = "osd";

pub struct OsdModule;

struct OsdWindow {
    window: NodeId,
    osd: Handle<Osd>,
    shown: bool,
}

impl Resource for OsdWindow {}

impl Module for OsdModule {
    fn install(self, app: &mut App) {
        let role = Role::Layer(LayerRole {
            layer: Layer::Overlay,
            anchor: Anchor::all(),
            exclusive_zone: 0,
            namespace: NAMESPACE.into(),
            keyboard_interactivity: KeyboardInteractivity::None,
            shell_role: Some(ShellRole::Osd),
        });
        let root = app.root();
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
        app.init_resource::<VolumeState>();
        let osd = app.spawn(window, OsdBuilder);
        app.insert_resource(OsdWindow {
            window,
            osd,
            shown: false,
        });
        sync_hidden(app);

        app.system(on_key)
            .system(on_hidden)
            .system(on_moved)
            .system(on_resized);
    }
}

pub(crate) fn show_osd(app: &mut App, kind: OsdKind) {
    app.resource_mut::<OsdWindow>().shown = true;
    sync_hidden(app);
    let osd = app.resource::<OsdWindow>().osd;
    app.emit(ShowOsd(kind), osd);
}

/// The layer OSD's window and widget, if [`OsdModule`] is installed: the
/// lock screen moves the widget into its surface while it shows, as it
/// does the status bar and the keyboard's keys.
pub fn layer_osd(app: &App) -> Option<(NodeId, Handle<Osd>)> {
    app.has_resource::<OsdWindow>().then(|| {
        let window = app.resource::<OsdWindow>();
        (window.window, window.osd)
    })
}

fn on_hidden(app: &mut App, e: &Emitted<OsdHidden>) {
    let osd = app.resource::<OsdWindow>().osd;
    if e.targets.contains(&osd.id()) {
        app.resource_mut::<OsdWindow>().shown = false;
        sync_hidden(app);
    }
}

fn on_moved(app: &mut App, m: &Moved) {
    if m.id == app.resource::<OsdWindow>().osd.id() {
        sync_hidden(app);
    }
}

fn on_resized(app: &mut App, e: &Emitted<Resized>) {
    let window = app.resource::<OsdWindow>().window;
    if !e.targets.contains(&window) || !app.has_resource::<Surfaces>() {
        return;
    }
    let (mut surfaces, mut wl) = app.query::<(ResMut<Surfaces>, ResMut<Wayland>)>();
    surfaces.set_input_region(window, Some(&[]), &mut wl);
}

/// Whether the OSD's own layer window should be hidden: hidden unless the
/// OSD is active and still inside its own window (not lent to the lock
/// screen).
fn window_hidden(app: &App) -> bool {
    let w = app.resource::<OsdWindow>();
    !(w.shown && app.parent(w.osd.id()) == Some(w.window))
}

fn sync_hidden(app: &mut App) {
    let window = app.resource::<OsdWindow>().window;
    set_window_hidden(app, window, window_hidden(app));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_window_stays_hidden_while_osd_is_lent() {
        let mut app = App::new();
        app.insert_resource(Atlas::new());
        app.add_module(LayoutModule)
            .add_module(WindowModule)
            .add_module(PaintModule)
            .add_module(MechanixTheme::dark())
            .add_module(RingModule::default())
            .add_module(TimerModule)
            .register_component::<Role>()
            .register_component::<NavItem>()
            .add_module(OsdModule);
        app.flush();

        let (window, osd) = layer_osd(&app).unwrap();
        let root = app.root();
        let lock_slot = app.spawn(root, div()).id();

        assert!(window_hidden(&app));

        // Showing at home reveals the layer window; lending hides it.
        show_osd(&mut app, OsdKind::Volume);
        app.flush();
        assert!(!window_hidden(&app));

        app.move_to(osd.id(), lock_slot);
        app.flush();
        assert!(window_hidden(&app));

        // Returning while still shown reveals the layer window again.
        app.move_to(osd.id(), window);
        app.flush();
        assert!(!window_hidden(&app));

        // Hiding while lent, then showing while lent, keeps the layer window hidden.
        app.emit(OsdHidden, osd);
        app.flush();
        assert!(window_hidden(&app));

        app.move_to(osd.id(), lock_slot);
        app.flush();
        show_osd(&mut app, OsdKind::Volume);
        app.flush();
        assert!(window_hidden(&app));

        app.emit(OsdHidden, osd);
        app.flush();
        app.move_to(osd.id(), window);
        app.flush();
        assert!(window_hidden(&app));
    }
}
