//! [`KeyboardModule`] — install the on-screen keyboard into a host app.

use mecha_wayland::prelude::*;

use crate::layout;
use crate::layout::KeyFace;
use crate::layout::emoji::Emoji;
use crate::layout::icons::Icons;
use crate::layout::tokens::Fonts;
use crate::modifiers::latch::LatchedState;
use crate::modifiers::shift::Shift;
use crate::protocol::input_method::InputMethodModule;
use crate::protocol::virtual_keyboard::VirtualKeyboardModule;
use crate::scale::{KeyboardGeometry, on_resized};
use crate::view::on_text_input_focused;
use crate::widget::surface::{InputRegion, KeyboardUI, KeyboardUIBuilder, ensure_input_region};
use crate::zone::ExclusiveZone;

/// Emoji draw this many times the keyboard's font size.
const EMOJI_SCALE: f32 = 1.2;

/// Installs the on-screen keyboard: binds `zwp_virtual_keyboard_v1` and
/// `zwp_input_method_v2`, loads the keymap, fonts and icons, and spawns the
/// keyboard's own bottom-anchored layer surface, unmapped until shown. Unlike
/// the screens, the keyboard owns its window (it maps and unmaps the surface
/// as it shows and hides), so it is not placed by the nav; the host shows it
/// with [`show_keyboard`](crate::show_keyboard), e.g. from a nav action.
///
/// Expects the host to have installed the `RingModule`, the [`WaylandModule`] (with [`WlSeat`]
/// and [`ZwlrLayerShellV1`] bound), the `WindowModule`, `InteractivityModule`
/// and a theme, and to have inserted the [`Atlas`]. The theme is the host's:
/// the keymap's `mode` is ignored.
///
/// The keyboard surface has the osk shell role, which stacks it by role
/// among the host's own surfaces; without shell roles, layer shell stacks
/// it, so add this after any other `Layer::Overlay` windows for it to stack
/// above them.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyboardModule {
    /// Empty space under the keys, logical px: room for a host's bottom-edge
    /// swipe strip, which should sit in a layer above the keyboard. Unlike
    /// the keys it does not follow the output width.
    pub bottom_gap: f32,
}

impl Module for KeyboardModule {
    fn install(self, app: &mut App) {
        // Virtual-keyboard-v1 and input-method-v2 modules — bind their globals
        // conditionally from `Globals` and handle their protocol events. These
        // must install after `WaylandModule` and after the seat is bound.
        app.add_module(VirtualKeyboardModule)
            .add_module(InputMethodModule);
        app.system(on_text_input_focused);
        spawn_ui(app, self.bottom_gap);
        // The physical keyboards attached, which minimize or hide this one.
        crate::osk_mode::install(app);
        // The output's width, which the keyboard spans and scales to.
        app.system(on_resized);
    }
}

/// The keyboard without its protocols: the keymap, latch, exclusive-zone and
/// visibility state, fonts and icons, and its surface, unmapped. What
/// [`KeyboardModule`] installs after binding them; public so a host can
/// build the keyboard headlessly, as the launcher's atlas budget test does.
#[doc(hidden)]
pub fn spawn_ui(app: &mut App, bottom_gap: f32) {
    // Load the keymap from layout.yaml (env var, local file, or bundled fallback).
    let keymap = layout::load_keymap();

    app.insert_resource(LatchedState::default());
    app.insert_resource(Shift::default());
    app.insert_resource(crate::modifiers::pointing_stick::PointingStickMode::default());
    app.insert_resource(crate::predict::TypingContext::default());
    let mut dictionaries = crate::dictionaries::Dictionaries::default();
    app.insert_resource(crate::predict::Prediction::from_config(
        &keymap.prediction,
        &mut dictionaries,
    ));
    let completion = crate::complete::Completion::new(
        crate::complete::config::CompletionConfig::hardcoded(),
        &mut dictionaries,
    );
    let suggestions = completion.enabled();
    let emoji_search = completion.has_emoji_search();
    app.insert_resource(completion);
    app.insert_resource(dictionaries);
    app.insert_resource(ExclusiveZone::default());
    crate::feedbackd::install(app);
    let mut geometry = KeyboardGeometry::new(keymap.keyboard);
    geometry.headless = !app.has_resource::<Surfaces>();
    geometry.hides_in_place = !geometry.headless && app.resource::<Surfaces>().hides_in_place();
    app.insert_resource(geometry);
    // Keyboard surface visibility — starts hidden; IM2 `activate`, a
    // corner swipe and a downward flick flip it through `KeyboardVisibilityExt`.
    crate::visibility::install(app);
    crate::pad::install(app);
    // The configured mode, no physical keyboard until
    // `osk_mode::install` looks.
    app.insert_resource(crate::osk_mode::OskModeState::default());

    let fonts = Fonts::load(&mut app.resource_mut::<Atlas>());
    let icons = Icons::load(
        &mut app.resource_mut::<Atlas>(),
        keymap.keyboard.font_size as u32,
    );
    app.insert_resource(icons);
    let emoji = Emoji::load(
        &mut app.resource_mut::<Atlas>(),
        keymap
            .views
            .iter()
            .flat_map(|v| v.keys())
            .filter_map(|k| match &k.face {
                KeyFace::Emoji(e) => Some(e.as_str()),
                _ => None,
            }),
        (f32::from(keymap.keyboard.font_size) * EMOJI_SCALE).round() as u32,
    );
    app.insert_resource(emoji);

    let root = app.root();
    let ui = app
        .spawn(
            root,
            KeyboardUIBuilder {
                root,
                fonts,
                keymap,
                bottom_gap,
                suggestions,
                emoji_search,
            },
        )
        .id();
    let (surface, keys) = app
        .widgets::<KeyboardUI>()
        .find(|(id, _)| *id == ui)
        .map(|(_, ui)| (ui.surface, ui.keys))
        .unwrap();
    app.insert_resource(surface);
    crate::lent::install(app, keys);
    app.insert_resource(InputRegion::default());
    app.system(ensure_input_region);
    app.system(crate::complete::refresh);

    // Starts hidden, as every hide leaves it.
    if app.has_resource::<Surfaces>() {
        let (mut surfaces, mut wl) = app.query::<(ResMut<Surfaces>, ResMut<Wayland>)>();
        surfaces.set_hidden(surface.window, true, &mut wl);
    }
}
