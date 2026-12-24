//! Carries out [`ShellAction`]s, and the sources of them that aren't global
//! shortcuts: a gamepad's Guide, and Escape.

use control_center::app_screens::AppScreen;
use control_center::{select_screen, selected_screen};
use input_devices::{Button, GamepadButton};
use keyboard::{are_keys_visible, dismiss_keyboard, show_keyboard};
use mecha_wayland::prelude::*;
use nav::core::{ContainerId, ExternalEvent};
use nav::shell::{NavExternal, is_nav_window, is_open, set_open};
use power_menu::{hide_power_menu, is_power_menu_open};
use shell_actions::ShellAction;

use crate::{CONTROL_CENTER, DRAWER, HOME_ID, PLACEHOLDER, RUNNING};

/// The shell's screens, topmost first.
const SCREENS: [ContainerId; 5] = [CONTROL_CENTER, RUNNING, PLACEHOLDER, DRAWER, HOME_ID];

pub fn install(app: &mut App) {
    app.system(on_action).system(on_gamepad).system(on_escape);
}

/// Not while locked: the lock screen stays what shows, though the
/// compositor still sends grabbed shortcuts, and pads are always heard.
fn on_action(app: &mut App, action: &ShellAction) {
    let locked = lockscreen::is_locked(app);
    perform(app, *action, locked);
}

fn perform(app: &mut App, action: ShellAction, locked: bool) {
    if locked {
        return;
    }
    tracing::debug!(?action, "shell action");
    // Over everything: whatever is asked for, it goes first.
    if is_power_menu_open(app) {
        hide_power_menu(app);
        if matches!(action, ShellAction::Back | ShellAction::CloseApp) {
            return;
        }
    }
    let top = top_screen(app);
    match action {
        ShellAction::Home => app.signal(NavExternal(ExternalEvent::HomeRequested)),
        ShellAction::Back => back(app, top),
        ShellAction::Recents if top == Some(RUNNING) => set_open(app, &[(RUNNING, false)]),
        ShellAction::Recents => set_open(app, &[(CONTROL_CENTER, false), (RUNNING, true)]),
        ShellAction::Drawer if top == Some(DRAWER) => set_open(app, &[(DRAWER, false)]),
        ShellAction::Drawer => set_open(
            app,
            &[
                (CONTROL_CENTER, false),
                (RUNNING, false),
                (PLACEHOLDER, false),
                (DRAWER, true),
            ],
        ),
        ShellAction::Notifications => panel(app, AppScreen::NotificationsScreen),
        ShellAction::QuickSettings => panel(app, AppScreen::QuickSettingsScreen),
        ShellAction::Keyboard if are_keys_visible(app) => dismiss_keyboard(app),
        ShellAction::Keyboard => show_keyboard(app),
        ShellAction::CloseApp if top.is_none() => close_app(app),
        // A shell screen hides the app: closing it unseen would surprise.
        ShellAction::CloseApp => {}
    }
}

/// The shell screen on top, or `None` when an app shows.
fn top_screen(app: &App) -> Option<ContainerId> {
    SCREENS.into_iter().find(|&id| is_open(app, id))
}

/// The keyboard lies under the control center and over the rest.
fn back(app: &mut App, top: Option<ContainerId>) {
    if top != Some(CONTROL_CENTER) && are_keys_visible(app) {
        dismiss_keyboard(app);
        return;
    }
    match top {
        None | Some(HOME_ID) => {}
        Some(screen) => set_open(app, &[(screen, false)]),
    }
}

/// Opens the control center on `screen`, or closes it if that shows.
fn panel(app: &mut App, screen: AppScreen) {
    let open = !is_open(app, CONTROL_CENTER) || selected_screen(app) != Some(screen);
    if open {
        select_screen(app, screen);
    }
    set_open(app, &[(CONTROL_CENTER, open)]);
}

fn close_app(app: &mut App) {
    if !(app.has_resource::<Toplevels>() && app.has_resource::<Wayland>()) {
        return;
    }
    let (toplevels, mut wl) = app.query::<(Res<Toplevels>, ResMut<Wayland>)>();
    let focused = toplevels.iter().find(|t| t.activated).map(|t| t.id);
    if let Some(id) = focused {
        toplevels.close(&mut wl, id);
    }
}

/// The pad is read beside a fullscreen game, so the game hears the press as
/// well.
fn on_gamepad(app: &mut App, e: &GamepadButton) {
    if let Some(action) = pad_action(e) {
        app.signal(action);
    }
}

/// Guide, let go of, goes home.
fn pad_action(e: &GamepadButton) -> Option<ShellAction> {
    (e.button == Button::Guide && !e.pressed).then_some(ShellAction::Home)
}

/// Escape is Back while a shell screen has the keyboard. A dialog's Escape
/// is its own, and an app's never comes here.
fn on_escape(app: &mut App, e: &KeyboardInput) {
    let plain = !(e.modifiers.shift || e.modifiers.ctrl || e.modifiers.alt || e.modifiers.logo);
    if e.meaning != KeyMeaning::Escape || e.state != KeyState::Pressed || !plain {
        return;
    }
    let window = app.resource::<KeyboardWindow>().0;
    if window.is_some_and(|w| is_nav_window(app, w)) {
        app.signal(ShellAction::Back);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::launcher;

    fn settle(app: &mut App) {
        app.flush();
        app.tick();
    }

    fn launcher_with_actions() -> App {
        let mut app = launcher();
        install(&mut app);
        app
    }

    fn act(app: &mut App, action: ShellAction) {
        app.signal(action);
        settle(app);
    }

    /// An app comes to the front.
    fn show_app(app: &mut App) {
        app.signal(NavExternal(ExternalEvent::WindowOpened));
        settle(app);
        assert_eq!(top_screen(app), None);
    }

    fn guide(pressed: bool) -> GamepadButton {
        GamepadButton {
            pad: input_devices::DeviceId(1),
            button: Button::Guide,
            pressed,
        }
    }

    #[test]
    fn guide_goes_home_when_let_go_of() {
        let mut app = launcher_with_actions();
        show_app(&mut app);
        app.signal(guide(true));
        settle(&mut app);
        assert_eq!(top_screen(&app), None, "not on the press");
        app.signal(guide(false));
        settle(&mut app);
        assert_eq!(top_screen(&app), Some(HOME_ID));
        let south = GamepadButton {
            button: Button::South,
            ..guide(false)
        };
        assert_eq!(pad_action(&south), None);
    }

    #[test]
    fn nothing_happens_while_locked() {
        let mut app = launcher_with_actions();
        show_app(&mut app);
        for action in ShellAction::ALL {
            perform(&mut app, action, true);
            settle(&mut app);
            assert_eq!(top_screen(&app), None, "{action:?}");
            assert!(!are_keys_visible(&app), "{action:?}");
        }
    }

    #[test]
    fn each_screen_opens_over_an_app_and_its_action_closes_it() {
        for (action, screen) in [
            (ShellAction::Recents, RUNNING),
            (ShellAction::Notifications, CONTROL_CENTER),
            (ShellAction::QuickSettings, CONTROL_CENTER),
        ] {
            let mut app = launcher_with_actions();
            show_app(&mut app);
            act(&mut app, action);
            assert_eq!(top_screen(&app), Some(screen), "{action:?}");
            act(&mut app, action);
            assert_eq!(top_screen(&app), None, "{action:?}");
        }
    }

    #[test]
    fn the_drawer_opens_from_anywhere_and_closes_to_home() {
        let mut app = launcher_with_actions();
        show_app(&mut app);
        act(&mut app, ShellAction::Recents);
        act(&mut app, ShellAction::Notifications);
        act(&mut app, ShellAction::Drawer);
        assert_eq!(top_screen(&app), Some(DRAWER));
        assert!(is_open(&app, HOME_ID), "it lies in home");
        // Covered, its action brings it back up.
        act(&mut app, ShellAction::Recents);
        assert_eq!(top_screen(&app), Some(RUNNING));
        act(&mut app, ShellAction::Drawer);
        assert_eq!(top_screen(&app), Some(DRAWER));
        act(&mut app, ShellAction::Drawer);
        assert_eq!(top_screen(&app), Some(HOME_ID));
    }

    #[test]
    fn the_other_panel_switches_rather_than_closes() {
        let mut app = launcher_with_actions();
        act(&mut app, ShellAction::Notifications);
        act(&mut app, ShellAction::QuickSettings);
        assert_eq!(top_screen(&app), Some(CONTROL_CENTER));
        assert_eq!(
            selected_screen(&mut app),
            Some(AppScreen::QuickSettingsScreen)
        );
        act(&mut app, ShellAction::QuickSettings);
        assert_eq!(top_screen(&app), Some(HOME_ID));
    }

    #[test]
    fn back_closes_the_topmost_screen_down_to_home() {
        let mut app = launcher_with_actions();
        act(&mut app, ShellAction::Drawer);
        act(&mut app, ShellAction::Recents);
        act(&mut app, ShellAction::Notifications);
        for left in [RUNNING, DRAWER, HOME_ID, HOME_ID] {
            act(&mut app, ShellAction::Back);
            assert_eq!(top_screen(&app), Some(left));
        }
        show_app(&mut app);
        act(&mut app, ShellAction::Back);
        assert_eq!(top_screen(&app), None);
    }

    #[test]
    fn escape_is_back_only_in_a_shell_screen() {
        let mut app = launcher_with_actions();
        let escape = |app: &mut App, window, modifiers| {
            app.resource_mut::<KeyboardWindow>().0 = window;
            app.signal(KeyboardInput {
                meaning: KeyMeaning::Escape,
                state: KeyState::Pressed,
                modifiers,
            });
            settle(app);
        };
        let windows: Vec<NodeId> = app.resource::<Windows>().iter().collect();
        let nav = windows.iter().copied().find(|&w| is_nav_window(&app, w));
        let other = windows.iter().copied().find(|&w| !is_nav_window(&app, w));
        assert!(
            nav.is_some() && other.is_some(),
            "both kinds, to tell apart"
        );

        act(&mut app, ShellAction::Recents);
        let none = Modifiers::default();
        let alt = Modifiers { alt: true, ..none };
        for (window, modifiers) in [(None, none), (other, none), (nav, alt)] {
            escape(&mut app, window, modifiers);
            assert_eq!(top_screen(&app), Some(RUNNING));
        }
        escape(&mut app, nav, none);
        assert_eq!(top_screen(&app), Some(HOME_ID));
    }
}
