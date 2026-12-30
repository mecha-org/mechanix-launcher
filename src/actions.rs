//! Carries out [`ShellAction`]s, and the source of them that `shell-actions`
//! doesn't have: a Back from focus navigation, such as Escape.

use control_center::app_screens::AppScreen;
use control_center::{select_screen, selected_screen};
use keyboard::{are_keys_visible, dismiss_keyboard, show_keyboard};
use mecha_wayland::prelude::*;
use nav::core::{ContainerId, ExternalEvent};
use nav::shell::{NavExternal, is_nav_window, is_open, open_with_keyboard, set_open};
use power_menu::{hide_power_menu, is_power_menu_open};
use shell_actions::ShellAction;

use crate::{CONTROL_CENTER, DRAWER, HOME_ID, PLACEHOLDER, RUNNING};

/// The shell's screens, topmost first.
const SCREENS: [ContainerId; 5] = [CONTROL_CENTER, RUNNING, PLACEHOLDER, DRAWER, HOME_ID];

pub fn install(app: &mut App) {
    app.system(on_action).system(on_back_unhandled);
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

/// Opens the control center on `screen`, or closes it if that shows. Asked
/// for by key, it takes the keyboard; swiped open, it leaves it with the app.
fn panel(app: &mut App, screen: AppScreen) {
    let open = !is_open(app, CONTROL_CENTER) || selected_screen(app) != Some(screen);
    if open {
        select_screen(app, screen);
        open_with_keyboard(app, CONTROL_CENTER);
    } else {
        set_open(app, &[(CONTROL_CENTER, false)]);
    }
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

/// A Back that nothing in a shell screen took closes the screen. A
/// dialog's is its own.
fn on_back_unhandled(app: &mut App, e: &BackUnhandled) {
    if is_nav_window(app, e.0) {
        app.signal(ShellAction::Back);
    }
}

#[cfg(test)]
mod tests {
    use keyboard::{KeysIntent, keys_take_pad};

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

    /// The drawer shares home's window: what the page under it has can't be
    /// reached, and Back leaves the search before it closes the drawer.
    #[test]
    fn the_drawer_opens_ready_to_type_and_keeps_the_focus() {
        let mut app = launcher_with_actions();
        act(&mut app, ShellAction::Drawer);
        let field = app.resource::<KeyboardFocus>().focused().unwrap();
        assert!(app.widget::<Input>(field).is_some());
        let home = app.component::<InWindow>(field).unwrap().0.unwrap();
        *app.component_mut::<LayoutStyle>(home).unwrap() =
            LayoutStyle::default().size(px(540.0), px(1080.0));
        app.resource_mut::<KeyboardWindow>().0 = Some(home);
        for _ in 0..3 {
            settle(&mut app);
        }

        app.signal(NavIntent::Move(NavDirection::Down));
        settle(&mut app);
        let row = app.resource::<NavFocus>().focused(home).unwrap();
        assert_ne!(row, field);
        for _ in 0..30 {
            app.signal(NavIntent::Move(NavDirection::Up));
            settle(&mut app);
        }
        assert_eq!(app.resource::<NavFocus>().focused(home), Some(field));

        app.signal(NavIntent::Back);
        settle(&mut app);
        assert_eq!(top_screen(&app), Some(DRAWER));
        app.signal(NavIntent::Back);
        settle(&mut app);
        assert_eq!(top_screen(&app), Some(HOME_ID));
    }

    /// The search by gamepad: the keys have the pad, East gives it to the
    /// list, South on the search takes it back, and East leaves for home.
    #[test]
    fn the_drawer_shares_a_gamepad_with_the_keys() {
        let mut app = launcher_with_actions();
        act(&mut app, ShellAction::Drawer);
        let field = app.resource::<KeyboardFocus>().focused().unwrap();
        let home = app.component::<InWindow>(field).unwrap().0.unwrap();
        *app.component_mut::<LayoutStyle>(home).unwrap() =
            LayoutStyle::default().size(px(540.0), px(1080.0));
        app.resource_mut::<KeyboardWindow>().0 = Some(home);
        show_keyboard(&mut app);
        for _ in 0..3 {
            settle(&mut app);
        }
        assert!(keys_take_pad(&app));

        app.signal(KeysIntent::Back);
        settle(&mut app);
        assert!(!are_keys_visible(&app) && !keys_take_pad(&app));
        assert_eq!(top_screen(&app), Some(DRAWER), "it stays");
        assert_eq!(app.resource::<NavFocus>().focused(home), Some(field));
        app.signal(NavIntent::Move(NavDirection::Down));
        settle(&mut app);
        assert_ne!(app.resource::<NavFocus>().focused(home), Some(field));
        app.signal(NavIntent::Move(NavDirection::Up));
        settle(&mut app);

        show_keyboard(&mut app);
        app.signal(NavIntent::Activate);
        settle(&mut app);
        assert!(keys_take_pad(&app));

        app.signal(KeysIntent::Back);
        settle(&mut app);
        app.signal(NavIntent::Back);
        settle(&mut app);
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

    /// The window of the control center, given a size and the keyboard.
    fn focus_panel(app: &mut App, (width, height): (f32, f32)) -> NodeId {
        let (center, _) = app
            .widgets::<control_center::control_center::ControlCenter>()
            .next()
            .unwrap();
        let window = app.component::<InWindow>(center).unwrap().0.unwrap();
        *app.component_mut::<LayoutStyle>(window).unwrap() =
            LayoutStyle::default().size(px(width), px(height));
        app.resource_mut::<KeyboardWindow>().0 = Some(window);
        for _ in 0..3 {
            settle(app);
        }
        window
    }

    #[test]
    fn the_control_center_is_used_by_key_from_its_tab_on() {
        let mut app = launcher_with_actions();
        // Sized before it opens, as the compositor does.
        let window = focus_panel(&mut app, (540.0, 1080.0));
        act(&mut app, ShellAction::QuickSettings);
        let focused = |app: &App| app.resource::<NavFocus>().focused(window).unwrap();
        let go = |app: &mut App, intent| {
            app.signal(intent);
            settle(app);
            focused(app)
        };
        use NavDirection::{Down, Left};

        let settings = go(&mut app, NavIntent::Move(Down));
        assert!(app.resource::<NavFocus>().is_visible());
        let notifications = go(&mut app, NavIntent::Move(Left));
        assert_ne!(notifications, settings);
        go(&mut app, NavIntent::Activate);
        assert_eq!(
            selected_screen(&mut app),
            Some(AppScreen::NotificationsScreen)
        );
        assert_eq!(focused(&app), notifications);
        go(&mut app, NavIntent::Move(Down));
        act(&mut app, ShellAction::QuickSettings);
        assert_eq!(focused(&app), settings, "on the tab asked for");
    }

    #[test]
    fn the_arrows_reach_every_quick_setting_either_way_up() {
        for size in [(540.0, 1080.0), (1080.0, 540.0)] {
            let mut app = launcher_with_actions();
            let window = focus_panel(&mut app, size);
            act(&mut app, ShellAction::QuickSettings);
            app.signal(NavIntent::Move(NavDirection::Down));
            settle(&mut app);
            let focused = |app: &App| app.resource::<NavFocus>().focused(window).unwrap();
            let mut reached = vec![focused(&app)];
            let mut next = 0;
            while let Some(&from) = reached.get(next) {
                next += 1;
                for direction in [
                    NavDirection::Up,
                    NavDirection::Down,
                    NavDirection::Left,
                    NavDirection::Right,
                ] {
                    app.signal(FocusItem(from));
                    settle(&mut app);
                    app.signal(NavIntent::Move(direction));
                    settle(&mut app);
                    let to = focused(&app);
                    if !reached.contains(&to) {
                        reached.push(to);
                    }
                }
            }
            // The tabs, POWER, two sliders, and the tiles that do something.
            assert_eq!(reached.len(), 2 + 1 + 2 + 3, "at {size:?}");
        }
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
