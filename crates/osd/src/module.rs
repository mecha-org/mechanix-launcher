use mecha_pulseaudio::VolumeState;
use mecha_wayland::prelude::*;

use crate::osd::{Osd, OsdBuilder, OsdHidden};
use crate::osd_signal::{OsdKind, ShowOsd, on_key};

const NAMESPACE: &str = "osd";

const ALL_SIDES: Anchor = Anchor::from_bits_truncate(
    Anchor::TOP.bits() | Anchor::BOTTOM.bits() | Anchor::LEFT.bits() | Anchor::RIGHT.bits(),
);

pub struct OsdModule;

struct OsdWindow {
    window: NodeId,
    osd: Handle<Osd>,
}

impl Resource for OsdWindow {}

impl Module for OsdModule {
    fn install(self, app: &mut App) {
        let role = Role::Layer(LayerRole {
            layer: Layer::Overlay,
            anchor: ALL_SIDES,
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
        app.insert_resource(OsdWindow { window, osd });
        set_hidden(app, true);

        app.system(on_key).system(on_hidden).system(on_resized);
    }
}

pub(crate) fn show_osd(app: &mut App, kind: OsdKind) {
    set_hidden(app, false);
    let osd = app.resource::<OsdWindow>().osd;
    app.emit(ShowOsd(kind), osd);
}

fn on_hidden(app: &mut App, e: &Emitted<OsdHidden>) {
    let osd = app.resource::<OsdWindow>().osd;
    if e.targets.contains(&osd.id()) {
        set_hidden(app, true);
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

fn set_hidden(app: &mut App, hidden: bool) {
    if !app.has_resource::<Surfaces>() || !app.has_resource::<Wayland>() {
        return;
    }
    let window = app.resource::<OsdWindow>().window;
    let (mut surfaces, mut wl) = app.query::<(ResMut<Surfaces>, ResMut<Wayland>)>();
    surfaces.set_hidden(window, hidden, &mut wl);
}
