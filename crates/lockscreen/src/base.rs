//! The process setup the launcher and the greeter share: the rendering
//! and layout modules, the theme and fonts, the status bar's icons, and
//! the ring, timer and buses. Each binary calls [`base_app`] first, then
//! installs what only it needs (its config namespace, audio, the
//! presentation module under its own app id, and its shell).

use assets::fonts::{GEIST_MONO, GEIST_MONO_BOLD, GEIST_MONO_LIGHT};
use mecha_wayland::mechanix_widgets::prelude::FontBook;
use mecha_wayland::prelude::*;
use screen::OrientationModule;
use status_bar::{DEFAULT_ICON_SIZE, StatusIcons};

/// GPU atlas pages, as both binaries use them: the keyboard's emoji
/// take colour pages.
pub const BUDGET: Budget = Budget {
    mono_pages: 4,
    color_pages: 3,
};

/// A new app with the modules and resources both binaries start from:
/// layout, paint, windows, orientation (the lock screen lays out by
/// it), interactivity, animation, scroll and render; the dark theme,
/// focus navigation, the fonts and the status bar's icons; and the ring, timer and the
/// system and session buses.
pub fn base_app() -> App {
    let mut app = App::new();
    app.add_module(LayoutModule)
        .add_module(PaintModule)
        .add_module(WindowModule)
        .add_module(OrientationModule)
        .add_module(InteractivityModule)
        // What rendering draws from: layout and paint as they stand.
        .add_module(AnimationModule)
        .add_module(ScrollModule)
        .add_module(RenderModule::default())
        .insert_resource(Atlas::new());
    app.add_module(MechanixTheme::dark());
    let (regular, light, bold) = {
        let mut atlas = app.resource_mut::<Atlas>();
        (
            atlas.add_font(GEIST_MONO).expect("GeistMono font loads"),
            atlas
                .add_font(GEIST_MONO_LIGHT)
                .expect("GeistMono Light font loads"),
            atlas
                .add_font(GEIST_MONO_BOLD)
                .expect("GeistMono Bold font loads"),
        )
    };
    crate::focus::install(&mut app);
    app.insert_resource(FontBook::new(regular).light(light).bold(bold));
    let icons = StatusIcons::load(&mut app.resource_mut::<Atlas>(), DEFAULT_ICON_SIZE)
        .expect("Status bar icons load");
    app.insert_resource(icons);
    app.add_module(RingModule::default())
        .add_module(TimerModule)
        .add_module(DBusModule::new().system().session());
    app
}
