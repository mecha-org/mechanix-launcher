//! Focus navigation in the shell's and the greeter's windows: the engine, and how its focus
//! looks.

use mecha_wayland::prelude::*;

/// Before anything that spawns a screen: its items need the components.
pub(crate) fn install(app: &mut App) {
    app.add_module(NavigationModule);
    set_ring(app, &ThemeChanged);
    app.system(set_ring);
}

fn set_ring(app: &mut App, _: &ThemeChanged) {
    let color = app.color(ColorRole::Primary);
    app.resource_mut::<FocusRing>().color = color;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_follows_the_theme() {
        let mut app = App::new();
        app.add_module(LayoutModule)
            .add_module(PaintModule)
            .add_module(WindowModule)
            .add_module(InteractivityModule)
            .add_module(AnimationModule)
            .add_module(ScrollModule)
            .add_module(MechanixTheme::dark());
        install(&mut app);
        let dark = MechanixTheme::dark().color(ColorRole::Primary);
        assert_eq!(app.resource::<FocusRing>().color, dark, "from the start");
        for theme in [MechanixTheme::light(), MechanixTheme::dark()] {
            let primary = theme.color(ColorRole::Primary);
            app.set_theme(theme);
            app.tick();
            assert_eq!(app.resource::<FocusRing>().color, primary);
        }
    }
}
