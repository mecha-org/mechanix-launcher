//! The user's shortcuts, `org.mechanix.shortcuts`.

use mecha_wayland::config::mxconfig::{self, Event, Value};
use mecha_wayland::prelude::*;

use crate::ShellAction;
use crate::shortcuts::{Bindings, bind};

mxconfig::client!("../../schemas/org.mechanix.shortcuts.toml");

pub(crate) fn install(app: &mut App) {
    app.system(on_settings);
    app.resource_mut::<Config>().request::<ShortcutsSettings>();
}

fn on_settings(app: &mut App, e: &ConfigEvent<ShortcutsSettings>) {
    let bindings = match &e.0 {
        Event::Opened(s) => read(s),
        // Read whole: which action wins a shortcut two ask for depends on
        // them all.
        Event::Changed(_) => read(&app.resource::<Client<ShortcutsSettings>>().0),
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
    bind(app, bindings);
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

    #[test]
    fn a_shortcut_goes_to_the_first_action_asking_for_it() {
        let list = |a: &[&str]| a.iter().map(|s| Value::from(*s)).collect::<Vec<_>>();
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
