//! The user's shortcuts, `org.mechanix.shortcuts`: the keyboard's and the
//! gamepad's.

use input_devices::Button;
use keyboard::PadKey;
use mecha_wayland::config::mxconfig::{self, Event, Value};
use mecha_wayland::prelude::*;

use crate::ShellAction;
use crate::gamepad::{self, Chord, Does, PadBindings, Typing};
use crate::shortcuts::{self, Bindings};

mxconfig::client!("schemas/org.mechanix.shortcuts.toml");

/// The settings are asked for: both modules need them.
struct Asked;
impl Resource for Asked {}

pub(crate) fn install(app: &mut App) {
    if app.has_resource::<Asked>() {
        return;
    }
    app.insert_resource(Asked);
    app.system(on_settings);
    app.resource_mut::<Config>().request::<ShortcutsSettings>();
}

fn on_settings(app: &mut App, e: &ConfigEvent<ShortcutsSettings>) {
    let (keys, pad) = match &e.0 {
        Event::Opened(s) => (read(s), read_pad(s)),
        // Read whole: which action wins a shortcut two ask for depends on
        // them all.
        Event::Changed(_) => {
            let s = &app.resource::<Client<ShortcutsSettings>>().0;
            (read(s), read_pad(s))
        }
        Event::OpenFailed(err) => {
            tracing::warn!("the shortcuts' settings: {err}");
            return;
        }
        Event::Diagnosed(problems) => {
            for problem in problems {
                tracing::warn!("the shortcuts' settings: {problem}");
            }
            return;
        }
        _ => return,
    };
    shortcuts::bind(app, keys);
    gamepad::bind(app, pad);
}

fn read(s: &ShortcutsSettings) -> Bindings {
    let accelerators = |action| match action {
        ShellAction::Home => s.home(),
        ShellAction::Back => s.back(),
        ShellAction::Recents => s.recents(),
        ShellAction::Drawer => s.drawer(),
        ShellAction::Notifications => s.notifications(),
        ShellAction::QuickSettings => s.quick_settings(),
        ShellAction::Keyboard => s.keyboard(),
        ShellAction::CloseApp => s.close_app(),
    };
    bindings(ShellAction::ALL.map(|action| (action, accelerators(action))))
}

fn read_pad(s: &ShortcutsSettings) -> PadBindings {
    let action = |action| match action {
        ShellAction::Home => s.pad_home(),
        ShellAction::Back => s.pad_back(),
        ShellAction::Recents => s.pad_recents(),
        ShellAction::Drawer => s.pad_drawer(),
        ShellAction::Notifications => s.pad_notifications(),
        ShellAction::QuickSettings => s.pad_quick_settings(),
        ShellAction::Keyboard => s.pad_keyboard(),
        ShellAction::CloseApp => s.pad_close_app(),
    };
    pad_bindings(
        ShellAction::ALL.map(|a| (a, action(a))),
        s.pad_send_guide(),
        [
            (NavIntent::Activate, s.pad_activate()),
            (NavIntent::Back, s.pad_nav_back()),
            (NavIntent::Menu, s.pad_menu()),
            (NavIntent::NextGroup, s.pad_next_group()),
            (NavIntent::PreviousGroup, s.pad_previous_group()),
        ],
        [
            (Typing::Press(PadKey::Backspace), s.pad_type_backspace()),
            (Typing::Press(PadKey::Space), s.pad_type_space()),
            (Typing::Press(PadKey::Shift), s.pad_type_shift()),
            (Typing::Press(PadKey::Enter), s.pad_type_enter()),
            (Typing::CaretLeft, s.pad_type_left()),
            (Typing::CaretRight, s.pad_type_right()),
        ],
    )
}

/// The first to ask for a button has it, and actions ask before navigation.
/// Typing may ask for what navigation has, but for selecting and going back:
/// they work on the keys too.
fn pad_bindings(
    actions: impl IntoIterator<Item = (ShellAction, Vec<Value>)>,
    send_guide: Vec<Value>,
    nav: impl IntoIterator<Item = (NavIntent, Vec<Value>)>,
    typing: impl IntoIterator<Item = (Typing, Vec<Value>)>,
) -> PadBindings {
    let mut out = PadBindings::default();
    let actions = actions
        .into_iter()
        .map(|(a, names)| (Does::Action(a), names));
    for (does, names) in actions.chain([(Does::SendGuide, send_guide)]) {
        for name in names.iter().filter_map(Value::as_str) {
            // Any other button the app has heard itself by then.
            let can = |c: &Chord| does != Does::SendGuide || c.guide || c.button == Button::Guide;
            let Some(chord) = chord(name).filter(can) else {
                tracing::warn!("{does:?}: {name} isn't a gamepad button it can have");
                continue;
            };
            match out.action(chord) {
                Some(first) if first != does => {
                    tracing::warn!("{name} is {first:?}'s button, so not {does:?}'s");
                }
                Some(_) => {}
                None => out.actions.push((chord, does)),
            }
        }
    }
    for (intent, names) in nav {
        for name in names.iter().filter_map(Value::as_str) {
            let Some(button) = alone(name) else {
                tracing::warn!("{intent:?}: {name} isn't a gamepad button it can have");
                continue;
            };
            let taken = out.action(Chord::alone(button)).is_some()
                || out.nav(button).is_some_and(|first| first != intent);
            if taken {
                tracing::warn!("{name} is taken, so not {intent:?}'s");
            } else if out.nav(button).is_none() {
                out.nav.push((button, intent));
            }
        }
    }
    for (what, names) in typing {
        for name in names.iter().filter_map(Value::as_str) {
            let Some(button) = alone(name) else {
                tracing::warn!("{what:?}: {name} isn't a gamepad button it can have");
                continue;
            };
            let taken = out.action(Chord::alone(button)).is_some()
                || matches!(out.nav(button), Some(NavIntent::Activate | NavIntent::Back))
                || out.typing(button).is_some_and(|first| first != what);
            if taken {
                tracing::warn!("{name} is taken, so not {what:?}'s");
            } else if out.typing(button).is_none() {
                out.typing.push((button, what));
            }
        }
    }
    out
}

/// A button by itself, and not Guide.
fn alone(name: &str) -> Option<Button> {
    let c = chord(name)?;
    (!c.guide && c.button != Button::Guide).then_some(c.button)
}

/// `South`, or `Guide+South`. Not the D-pad, which moves.
fn chord(name: &str) -> Option<Chord> {
    let (guide, button) = match name.split_once('+') {
        Some((held, button)) => (Some(held), button),
        None => (None, name),
    };
    if let Some(held) = guide
        && held.trim().parse() != Ok(Button::Guide)
    {
        return None;
    }
    let button: Button = button.trim().parse().ok()?;
    let moves = gamepad::direction_of(button).is_some();
    let twice = guide.is_some() && button == Button::Guide;
    (!moves && !twice).then_some(Chord {
        guide: guide.is_some(),
        button,
    })
}

/// One entry per shortcut: the first action to ask for it has it.
fn bindings(asked: impl IntoIterator<Item = (ShellAction, Vec<Value>)>) -> Bindings {
    let mut out = Bindings::new();
    for (action, accelerators) in asked {
        for accelerator in accelerators.iter().filter_map(Value::as_str) {
            match out.iter().find(|(a, _)| a == accelerator) {
                Some((_, first)) if *first != action => {
                    tracing::warn!("{accelerator} is {first:?}'s shortcut, so not {action:?}'s");
                }
                Some(_) => {}
                None => out.push((accelerator.to_owned(), action)),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use mxconfig::Source;
    use mxconfig::host::Roots;
    use wayland::fake::Fake;

    use super::*;
    use crate::ShortcutsModule;

    const REGISTRY: ObjectId = ObjectId(2);
    const OP_GRAB: u16 = 1;

    /// The accelerators asked for since the last look.
    fn sent(f: &mut Fake) -> Vec<String> {
        // A turn for the settings, the tick that raises them, then a turn
        // for the requests that makes.
        Ring::turn(&mut f.app);
        f.app.tick();
        f.turn();
        f.requests()
            .iter()
            .filter(|r| r.sender != REGISTRY && r.opcode == OP_GRAB)
            .filter_map(|r| r.reader().string())
            .collect()
    }

    fn write(dir: &Path, text: &str) {
        let dir = dir.join("user/mechanix/shortcuts");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), text).unwrap();
    }

    /// The user's file over the shipped defaults, read at the start and
    /// again when it changes.
    #[test]
    fn the_settings_file_decides_what_is_grabbed() {
        let dir = std::env::temp_dir().join(format!("shell-actions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "home = [\"<Super>h\"]\ndrawer = []\n");
        let source = Source::with_roots(Roots {
            schema_dirs: vec![],
            vendor_dir: None,
            admin_dir: None,
            user_dir: Some(dir.join("user")),
            lock_dir: Some(dir.join("run")),
            manifest_dir: None,
            serving: None,
        });
        let mut f = Fake::new(&[("mx_accelerators_v1", 1)], |m| m);
        f.app
            .add_module(ConfigModule::new().with_source(source))
            .add_module(ShortcutsModule);
        let grabs = sent(&mut f);
        assert_eq!(
            grabs,
            [
                "<Super>h",
                "<Super>BackSpace",
                "<Alt>Tab",
                "<Super>Tab",
                "<Super>n",
                "<Super>c",
                "<Super>k",
                "<Super>w",
            ]
        );

        write(&dir, "home = [\"<Super>h\"]\ndrawer = [\"<Super>space\"]\n");
        assert_eq!(sent(&mut f), ["<Super>space"], "only what differs");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn list(names: &[&str]) -> Vec<Value> {
        names.iter().map(|s| Value::from(*s)).collect()
    }

    fn with_guide(button: Button) -> Chord {
        Chord {
            guide: true,
            button,
        }
    }

    /// The defaults, and the user's changes, reach the adapter.
    #[test]
    fn the_settings_file_decides_what_a_pad_does() {
        let dir = std::env::temp_dir().join(format!("shell-pads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let source = Source::with_roots(Roots {
            schema_dirs: vec![],
            vendor_dir: None,
            admin_dir: None,
            user_dir: Some(dir.join("user")),
            lock_dir: Some(dir.join("run")),
            manifest_dir: None,
            serving: None,
        });
        write(&dir, "");
        let mut f = Fake::new(&[], |m| m);
        f.app
            .add_module(ConfigModule::new().with_source(source))
            .init_resource::<KeyboardWindow>()
            .add_module(crate::GamepadModule);
        let read = |f: &mut Fake| {
            Ring::turn(&mut f.app);
            f.app.tick();
            gamepad::bound(&f.app)
        };
        let b = read(&mut f);
        for (chord, action) in [
            (Chord::alone(Button::Guide), ShellAction::Home),
            (with_guide(Button::South), ShellAction::Drawer),
            (with_guide(Button::North), ShellAction::Recents),
            (with_guide(Button::Select), ShellAction::Notifications),
            (with_guide(Button::Start), ShellAction::QuickSettings),
            (with_guide(Button::West), ShellAction::Keyboard),
            (with_guide(Button::East), ShellAction::CloseApp),
        ] {
            assert_eq!(b.action(chord), Some(Does::Action(action)));
        }
        let shoulder = with_guide(Button::RightShoulder);
        assert_eq!(b.action(shoulder), Some(Does::SendGuide));
        assert_eq!((b.actions.len(), b.nav.len(), b.typing.len()), (8, 5, 6));
        let press = |key| Some(Typing::Press(key));
        assert_eq!(b.typing(Button::West), press(PadKey::Backspace));
        assert_eq!(b.typing(Button::North), press(PadKey::Space));
        assert_eq!(b.typing(Button::LeftTrigger), press(PadKey::Shift));
        assert_eq!(b.typing(Button::RightTrigger), press(PadKey::Enter));
        assert_eq!(b.typing(Button::LeftShoulder), Some(Typing::CaretLeft));
        assert_eq!(b.nav(Button::South), Some(NavIntent::Activate));
        assert_eq!(b.nav(Button::East), Some(NavIntent::Back));

        write(
            &dir,
            "pad_activate = [\"East\"]\npad_nav_back = [\"South\"]\n",
        );
        let b = read(&mut f);
        assert_eq!(b.nav(Button::East), Some(NavIntent::Activate));
        assert_eq!(b.nav(Button::South), Some(NavIntent::Back));
        assert_eq!(b.actions.len(), 8, "the rest stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The greeter's user may have no home to keep settings in.
    #[test]
    fn a_pad_works_with_nowhere_to_keep_settings() {
        for user_dir in [None, Some("/proc/none/user".into())] {
            let source = Source::with_roots(Roots {
                schema_dirs: vec![],
                vendor_dir: None,
                admin_dir: None,
                user_dir,
                lock_dir: None,
                manifest_dir: None,
                serving: None,
            });
            let mut f = Fake::new(&[], |m| m);
            f.app
                .add_module(ConfigModule::new().with_source(source))
                .init_resource::<KeyboardWindow>()
                .add_module(crate::GamepadModule);
            Ring::turn(&mut f.app);
            f.app.tick();
            let b = gamepad::bound(&f.app);
            assert_eq!((b.actions.len(), b.nav.len(), b.typing.len()), (8, 5, 6));
        }
    }

    #[test]
    fn a_pads_button_does_one_thing_and_actions_come_first() {
        let b = pad_bindings(
            [
                (ShellAction::Home, list(&["guide", "Guide + Start"])),
                (ShellAction::Back, list(&["Guide+Start", "North"])),
                (
                    ShellAction::Drawer,
                    list(&["Guide+Guide", "Guide+DPadUp", "Select+Start", "A", ""]),
                ),
            ],
            list(&["Guide", "Guide+LeftStick", "Paddle1"]),
            [
                (NavIntent::Activate, list(&["South", "South", "Guide"])),
                (NavIntent::Back, list(&["South", "East"])),
                (NavIntent::Menu, list(&["North", "Guide+West", "DPadUp"])),
                (NavIntent::NextGroup, list(&["RightShoulder"])),
            ],
            [
                (
                    Typing::Press(PadKey::Space),
                    list(&["South", "East", "North", "Guide", "West"]),
                ),
                (Typing::CaretRight, list(&["West", "RightShoulder"])),
            ],
        );
        assert_eq!(
            b.actions,
            [
                (Chord::alone(Button::Guide), Does::Action(ShellAction::Home)),
                (with_guide(Button::Start), Does::Action(ShellAction::Home)),
                (Chord::alone(Button::North), Does::Action(ShellAction::Back)),
                (with_guide(Button::LeftStick), Does::SendGuide),
            ]
        );
        assert_eq!(
            b.nav,
            [
                (Button::South, NavIntent::Activate),
                (Button::East, NavIntent::Back),
                (Button::RightShoulder, NavIntent::NextGroup),
            ]
        );
        assert_eq!(
            b.typing,
            [
                (Button::West, Typing::Press(PadKey::Space)),
                (Button::RightShoulder, Typing::CaretRight),
            ]
        );
    }

    #[test]
    fn a_shortcut_goes_to_the_first_action_asking_for_it() {
        let got = bindings([
            (ShellAction::Home, list(&["<Super>d", "<Super>d"])),
            (ShellAction::Back, list(&[])),
            (ShellAction::Drawer, list(&["<Super>d", "<Super>a"])),
        ]);
        assert_eq!(
            got,
            [
                ("<Super>d".to_owned(), ShellAction::Home),
                ("<Super>a".to_owned(), ShellAction::Drawer),
            ]
        );
    }
}
