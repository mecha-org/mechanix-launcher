pub mod backpressure;
mod headsup_card;
pub mod headsup_queue;
pub mod headsup_signal;

use std::time::Duration;

use mecha_wayland::prelude::*;

use crate::notification_store::Entry;
use headsup_card::{HeadsupCard, HeadsupCardBuilder};
use headsup_queue::HeadsupQueue;

const NAMESPACE: &str = "headsup";
pub(crate) const SHOW_FOR: Duration = Duration::from_secs(2);
const EDGE_GAP: f32 = 2.0;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Banner {
    #[default]
    Hidden,
    Shown,
}
impl Resource for Banner {}

pub struct ShowHeadsup(pub Entry);
impl Event for ShowHeadsup {}

struct HeadsupHidden;
impl Event for HeadsupHidden {}

struct HeadsupWindow {
    window: NodeId,
    headsup: Handle<Headsup>,
}
impl Resource for HeadsupWindow {}

pub struct HeadsupBuilder;

pub struct Headsup {
    banner: Option<Handle<HeadsupCard>>,
}

impl Build for HeadsupBuilder {
    type Widget = Headsup;
}

impl Widget for Headsup {
    type Builder = HeadsupBuilder;

    fn build(_: HeadsupBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .fill()
            .column()
            .justify(Justify::Start)
            .padding_all(percent(EDGE_GAP))
            .hidden();

        let hide = s.add_timeout(SHOW_FOR, move |ctx, _| {
            ctx.emit(HeadsupHidden, me);
        });

        s.on::<ShowHeadsup>(me, move |ctx, e| {
            if let Some(old) = ctx.me().banner.take() {
                ctx.remove(old);
            }
            let banner = ctx.spawn(me, HeadsupCardBuilder { entry: e.0.clone() });
            ctx.me().banner = Some(banner);
            ctx.set_display(Display::Flex);
            ctx.start_timer(hide);
        });

        s.on::<HeadsupHidden>(me, |ctx, _| {
            if let Some(old) = ctx.me().banner.take() {
                ctx.remove(old);
            }
            ctx.set_display(Display::Hidden);
        });

        Headsup { banner: None }
    }
}

pub(crate) fn install(app: &mut App) {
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
    let headsup = app.spawn(window, HeadsupBuilder);
    app.insert_resource(HeadsupWindow { window, headsup });
    app.init_resource::<HeadsupQueue>();
    app.init_resource::<Banner>();
    app.init_resource::<headsup_signal::Drawer>();
    set_window_hidden(app, window, true);

    app.system(on_hidden).system(on_resized);
}

pub(crate) fn show_next(app: &mut App) {
    let (window, headsup) = {
        let w = app.resource::<HeadsupWindow>();
        (w.window, w.headsup)
    };
    let next = backpressure::next(app);
    let Some(entry) = next else {
        *app.resource_mut::<Banner>() = Banner::Hidden;
        set_window_hidden(app, window, true);
        return;
    };
    *app.resource_mut::<Banner>() = Banner::Shown;
    set_window_hidden(app, window, false);
    app.emit(ShowHeadsup(entry), headsup);
}

fn on_hidden(app: &mut App, e: &Emitted<HeadsupHidden>) {
    let headsup = app.resource::<HeadsupWindow>().headsup;
    if e.targets.contains(&headsup.id()) {
        show_next(app);
    }
}

fn on_resized(app: &mut App, e: &Emitted<Resized>) {
    let window = app.resource::<HeadsupWindow>().window;
    if !e.targets.contains(&window) || !app.has_resource::<Surfaces>() {
        return;
    }
    let (mut surfaces, mut wl) = app.query::<(ResMut<Surfaces>, ResMut<Wayland>)>();
    surfaces.set_input_region(window, Some(&[]), &mut wl);
}
