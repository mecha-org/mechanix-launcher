//! Global shortcuts: accelerators grabbed from the compositor, each running
//! one [`ShellAction`].

use std::rc::Rc;

use mecha_wayland::prelude::*;
use services::{Key, KeyAction, grab_key, release_key};

use crate::ShellAction;

/// The accelerators and what each runs, no accelerator twice.
pub(crate) type Bindings = Vec<(String, ShellAction)>;

/// Grabs the shortcuts in the `org.mechanix.shortcuts` settings and signals
/// their [`ShellAction`]s. Install after `ConfigModule` and `WaylandModule`.
/// Without `mx_accelerators_v1` it does nothing.
pub struct ShortcutsModule;

impl Module for ShortcutsModule {
    fn install(self, app: &mut App) {
        app.init_resource::<Shortcuts>().system(on_key);
        crate::settings::install(app);
    }
}

#[derive(Default)]
struct Shortcuts {
    bindings: Bindings,
    /// The shortcut held down: the compositor repeats its press, which is
    /// not another one.
    held: Option<Rc<str>>,
}
impl Resource for Shortcuts {}

/// Make `new` the shortcuts, grabbing and releasing only what differs.
pub(crate) fn bind(app: &mut App, new: Bindings) {
    if !app.has_resource::<Shortcuts>() {
        return;
    }
    let old = std::mem::take(&mut app.resource_mut::<Shortcuts>().bindings);
    let has = |b: &Bindings, accelerator: &str| b.iter().any(|(a, _)| a == accelerator);
    for (accelerator, _) in old.iter().filter(|(a, _)| !has(&new, a)) {
        release_key(app, accelerator);
        // Released while held, its release is never heard.
        let mut shortcuts = app.resource_mut::<Shortcuts>();
        if shortcuts.held.as_deref() == Some(accelerator) {
            shortcuts.held = None;
        }
    }
    for (accelerator, _) in new.iter().filter(|(a, _)| !has(&old, a)) {
        if !grab_key(app, accelerator) {
            tracing::info!("the compositor offers no global shortcuts");
            break;
        }
    }
    app.resource_mut::<Shortcuts>().bindings = new;
}

fn on_key(app: &mut App, e: &Key) {
    let action = {
        let mut shortcuts = app.resource_mut::<Shortcuts>();
        let Some(action) = shortcuts
            .bindings
            .iter()
            .find(|(a, _)| **a == *e.accelerator)
            .map(|(_, action)| *action)
        else {
            return;
        };
        match e.action {
            KeyAction::Pressed { .. } => {
                if shortcuts.held.as_ref() == Some(&e.accelerator) {
                    return;
                }
                shortcuts.held = Some(e.accelerator.clone());
                action
            }
            KeyAction::Released { .. } => {
                shortcuts.held = None;
                return;
            }
            KeyAction::Failed(error) => {
                tracing::warn!(
                    "{action:?}'s shortcut {} was refused (error {error})",
                    e.accelerator
                );
                return;
            }
            KeyAction::Grabbed => return,
        }
    };
    app.signal(action);
}

#[cfg(test)]
mod tests {
    use wayland::fake::Fake;

    use super::*;

    const OP_GRAB: u16 = 1;
    const OP_UNGRAB: u16 = 2;

    #[derive(Default)]
    struct Heard(Vec<ShellAction>);
    impl Resource for Heard {}

    fn fake() -> Fake {
        let mut f = Fake::new(&[("mx_accelerators_v1", 1)], |m| m);
        f.app
            .init_resource::<Heard>()
            .init_resource::<Shortcuts>()
            .system(on_key)
            .system(|app: &mut App, a: &ShellAction| app.resource_mut::<Heard>().0.push(*a));
        f
    }

    fn bindings(b: &[(&str, ShellAction)]) -> Bindings {
        b.iter().map(|(a, s)| ((*a).to_owned(), *s)).collect()
    }

    fn key(f: &mut Fake, accelerator: &str, action: KeyAction) {
        f.app.signal(Key {
            accelerator: accelerator.into(),
            action,
        });
        f.app.flush();
    }

    fn heard(f: &mut Fake) -> Vec<ShellAction> {
        std::mem::take(&mut f.app.resource_mut::<Heard>().0)
    }

    const PRESSED: KeyAction = KeyAction::Pressed { timestamp: 1 };
    const RELEASED: KeyAction = KeyAction::Released { timestamp: 2 };

    #[test]
    fn a_held_shortcut_runs_once() {
        let mut f = fake();
        bind(&mut f.app, bindings(&[("<Super>d", ShellAction::Home)]));
        key(&mut f, "<Super>d", PRESSED);
        key(&mut f, "<Super>d", PRESSED);
        assert_eq!(heard(&mut f), [ShellAction::Home]);
        key(&mut f, "<Super>d", RELEASED);
        key(&mut f, "<Super>d", PRESSED);
        assert_eq!(heard(&mut f), [ShellAction::Home]);
        key(&mut f, "XF86PowerOff", PRESSED);
        assert_eq!(heard(&mut f), [], "not one of ours");
    }

    #[test]
    fn a_change_grabs_and_releases_only_what_differs() {
        let mut f = fake();
        bind(
            &mut f.app,
            bindings(&[
                ("<Super>d", ShellAction::Home),
                ("<Super>a", ShellAction::Drawer),
            ]),
        );
        f.turn();
        let grabs: Vec<_> = f
            .requests()
            .into_iter()
            .filter(|r| r.opcode == OP_GRAB)
            .collect();
        let accelerators = grabs.last().expect("grabs").sender;
        for (id, name) in [(1, "<Super>d"), (2, "<Super>a")] {
            f.send(accelerators.0, 0, |w| {
                w.string(name);
                w.uint(id);
            });
        }
        f.turn();
        f.requests();

        // Home's moves; the drawer's now shows recent apps.
        key(&mut f, "<Super>d", PRESSED);
        heard(&mut f);
        bind(
            &mut f.app,
            bindings(&[
                ("<Super>h", ShellAction::Home),
                ("<Super>a", ShellAction::Recents),
            ]),
        );
        f.turn();
        let sent: Vec<_> = f
            .requests()
            .into_iter()
            .filter(|r| r.sender == accelerators)
            .collect();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert_eq!(
            (sent[0].opcode, sent[0].reader().uint()),
            (OP_UNGRAB, Some(1)),
            "<Super>d let go of"
        );
        assert_eq!(sent[1].opcode, OP_GRAB);
        assert_eq!(sent[1].reader().string().as_deref(), Some("<Super>h"));
        assert_eq!(f.app.resource::<Shortcuts>().held, None);

        key(&mut f, "<Super>a", PRESSED);
        assert_eq!(heard(&mut f), [ShellAction::Recents]);
    }
}
