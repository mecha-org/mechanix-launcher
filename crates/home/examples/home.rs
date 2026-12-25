//! Run the home screen on its own, without the launcher shell.
//! `cargo run -p home --example home`
//!
//! In a Wayland session, press and drag left/right with a mouse or touch, then
//! release to switch instantly between icon-marked pages. Left advances,
//! right goes back, and outward swipes at either end stay on the current page.
//! Gesture claims and page changes are logged to the terminal.
//! The first page contains demonstration widgets on a 4×8 grid.
//! The second page shows the installed apps, from the registry; tapping
//! one launches it for real.
//!
//! Hold an item for 250 ms to enter Edit mode, then drag without lifting.
//! In Edit mode, grab items directly. Neighbours rearrange as you drag.
//! Release to snap to the preview; long-press empty space to leave Edit mode.
//! Edit mode shows a × button on each item; click it to remove that item.
//! A strip appears at the top while editing; its button toggles between
//! Edit and Resize mode, and the grid shrinks beneath it.

use home::HomeScreen;
use mecha_wayland::mechanix_widgets::prelude::FontBook;
use mecha_wayland::prelude::*;
use screen::Screen;

/// Stop the standalone event loop when the compositor closes its window.
struct CloseHandler;

struct CloseHandlerBuilder {
    window: NodeId,
}

impl Build for CloseHandlerBuilder {
    type Widget = CloseHandler;
}

impl Widget for CloseHandler {
    type Builder = CloseHandlerBuilder;

    fn build(b: Self::Builder, _: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        s.on::<CloseRequested>(b.window, |ctx, _| ctx.signal(Stop::Success));
        CloseHandler
    }
}

fn main() -> std::process::ExitCode {
    // Examples have their own entry point; the launcher's subscriber is not run.
    tracing_subscriber::fmt().init();
    let mut app = App::new();
    app.add_module(LayoutModule)
        .add_module(PaintModule)
        .add_module(WindowModule)
        .add_module(InteractivityModule)
        .add_module(AnimationModule)
        .add_module(ScrollModule)
        .add_module(NavigationModule)
        .add_module(RenderModule::default())
        .insert_resource(Atlas::new());
    app.add_module(MechanixTheme::dark());

    let font = app
        .resource_mut::<Atlas>()
        .add_font(assets::fonts::GEIST_MONO)
        .expect("Geist Mono font loads");
    app.insert_resource(FontBook::new(font));

    app.add_module(RingModule::default())
        .add_module(TimerModule)
        .add_module(
            WaylandModule::new()
                .bind::<WlCompositor>()
                .bind::<ZwpLinuxDmabufV1>()
                .bind::<XdgWmBase>()
                .bind::<WlSeat>(),
        )
        .add_module(PresentationModule {
            app_id: "mecha.home_example".into(),
            budget: Budget::default(),
        });

    // The registry home's second page builds its tiles from: every
    // installed app, scanned from the host's data dirs.
    app.add_module(apps::RegistryModule {
        data_dirs: apps::host_sources().0,
    });

    let root = app.root();
    let window = app.spawn(
        root,
        window()
            .title("Home")
            .layout(LayoutStyle::default().size(px(480.0), px(800.0))),
    );
    app.spawn(
        root,
        CloseHandlerBuilder {
            window: window.id(),
        },
    );
    HomeScreen.build(&mut app, window.id());
    app.run()
}
