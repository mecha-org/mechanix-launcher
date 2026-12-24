//! Hardware keys grabbed from the compositor, through one
//! `mx_accelerators_v1` for the whole shell. Grabs are per key: the power
//! key is mxpowerd's, grabbed through its own binding.
//!
//! - [`grab_key`] asks for an accelerator (`XF86AudioRaiseVolume`, ...).
//!   The first call binds it. [`release_key`] gives it back.
//! - Everything about a grabbed key comes back as a [`Key`]: whether the
//!   grab took, then its presses and releases.
//! - The compositor repeats a held grabbed key: each repeat is another
//!   [`KeyAction::Pressed`], until the [`KeyAction::Released`].

use std::rc::Rc;

use mecha_wayland::prelude::*;

/// Something about a key grabbed with [`grab_key`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// As it was given to [`grab_key`].
    pub accelerator: Rc<str>,
    pub action: KeyAction,
}
impl Signal for Key {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    /// The compositor gave us the key.
    Grabbed,
    /// The compositor refused it, with its error code.
    Failed(u32),
    /// Pressed, or repeated while held. The timestamp is in ms.
    Pressed {
        timestamp: u32,
    },
    Released {
        timestamp: u32,
    },
}

struct Keys {
    accelerators: MxAcceleratorsV1,
    grabs: Vec<Grab>,
}
impl Resource for Keys {}

/// One accelerator asked of the compositor.
struct Grab {
    accelerator: Rc<str>,
    /// The action id, once granted.
    id: Option<u32>,
    /// [`grab_key`] calls not yet undone by [`release_key`]. A grab at none
    /// waits for its id, without which it can't be given back.
    users: u32,
}

/// Grab `accelerator`. False if the compositor does not offer
/// `mx_accelerators_v1`, and nothing will come of it. Grabbed already, it is
/// shared, and no second [`KeyAction::Grabbed`] comes.
pub fn grab_key(app: &mut App, accelerator: &str) -> bool {
    if !app.has_resource::<Keys>() {
        let bound = {
            let (globals, mut wl) = app.query::<(Res<Globals>, ResMut<Wayland>)>();
            globals.bind_if_offered::<MxAcceleratorsV1>(&mut wl, 1)
        };
        let Some(accelerators) = bound else {
            return false;
        };
        app.insert_resource(Keys {
            accelerators,
            grabs: Vec::new(),
        });
        app.system(on_accelerators);
    }
    let (mut keys, mut wl) = app.query::<(ResMut<Keys>, ResMut<Wayland>)>();
    if let Some(grab) = keys
        .grabs
        .iter_mut()
        .find(|g| *g.accelerator == *accelerator)
    {
        grab.users += 1;
    } else {
        keys.grabs.push(Grab {
            accelerator: accelerator.into(),
            id: None,
            users: 1,
        });
        keys.accelerators.grab(&mut wl, accelerator);
    }
    true
}

/// Undo one [`grab_key`] of `accelerator`. The last one gives it back to the
/// compositor; held down at that moment, it sends no
/// [`KeyAction::Released`].
pub fn release_key(app: &mut App, accelerator: &str) {
    if !app.has_resource::<Keys>() {
        return;
    }
    let (mut keys, mut wl) = app.query::<(ResMut<Keys>, ResMut<Wayland>)>();
    let Some(i) = keys
        .grabs
        .iter()
        .position(|g| *g.accelerator == *accelerator)
    else {
        return;
    };
    let grab = &mut keys.grabs[i];
    grab.users = grab.users.saturating_sub(1);
    if grab.users == 0
        && let Some(id) = grab.id
    {
        keys.grabs.remove(i);
        keys.accelerators.ungrab(&mut wl, id);
    }
}

fn on_accelerators(app: &mut App, e: &MxAcceleratorsV1Event) {
    let key = {
        let (mut keys, mut wl) = app.query::<(ResMut<Keys>, ResMut<Wayland>)>();
        heard(&mut keys, &mut wl, e)
    };
    if let Some((accelerator, action)) = key {
        app.signal(Key {
            accelerator,
            action,
        });
    }
}

/// Which of our accelerators `e` is about, and what happened to it. One
/// released before it was granted is given back here.
fn heard(
    keys: &mut Keys,
    wl: &mut Wayland,
    e: &MxAcceleratorsV1Event,
) -> Option<(Rc<str>, KeyAction)> {
    use MxAcceleratorsV1Event as E;
    let by_action = |keys: &Keys, id: u32| {
        let grab = keys.grabs.iter().find(|g| g.id == Some(id))?;
        Some(grab.accelerator.clone())
    };
    let by_name = |keys: &Keys, name: &str| keys.grabs.iter().position(|g| *g.accelerator == *name);
    match e {
        E::Grabbed {
            accelerators,
            accelerator,
            action_id,
        } if *accelerators == keys.accelerators => {
            let i = by_name(keys, accelerator)?;
            if keys.grabs[i].users == 0 {
                keys.grabs.remove(i);
                keys.accelerators.ungrab(wl, *action_id);
                return None;
            }
            let grab = &mut keys.grabs[i];
            grab.id = Some(*action_id);
            Some((grab.accelerator.clone(), KeyAction::Grabbed))
        }
        E::GrabFailed {
            accelerators,
            accelerator,
            error,
        } if *accelerators == keys.accelerators => {
            // Forgotten, so it can be asked for again.
            let i = by_name(keys, accelerator)?;
            let grab = keys.grabs.remove(i);
            let failed = KeyAction::Failed(u32::from(*error));
            (grab.users > 0).then_some((grab.accelerator, failed))
        }
        E::Pressed {
            accelerators,
            action_id,
            time,
        } if *accelerators == keys.accelerators => {
            let pressed = KeyAction::Pressed { timestamp: *time };
            Some((by_action(keys, *action_id)?, pressed))
        }
        E::Released {
            accelerators,
            action_id,
            time,
        } if *accelerators == keys.accelerators => {
            let released = KeyAction::Released { timestamp: *time };
            Some((by_action(keys, *action_id)?, released))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use wayland::fake::{Fake, Request};

    use super::*;

    const REGISTRY: u32 = 2;
    const OP_REGISTRY_BIND: u16 = 0;
    const OP_GRAB: u16 = 1;
    const OP_UNGRAB: u16 = 2;
    const EV_GRABBED: u16 = 0;
    const EV_GRAB_FAILED: u16 = 1;
    const EV_PRESSED: u16 = 2;
    const EV_RELEASED: u16 = 3;

    const POWER: &str = "XF86PowerOff";
    const RAISE: &str = "XF86AudioRaiseVolume";

    #[derive(Default)]
    struct Heard(Vec<Key>);
    impl Resource for Heard {}

    fn fake(globals: &[(&str, u32)]) -> Fake {
        let mut f = Fake::new(globals, |m| m);
        f.app
            .init_resource::<Heard>()
            .system(|app: &mut App, k: &Key| app.resource_mut::<Heard>().0.push(k.clone()));
        f
    }

    /// The ids the app bound `mx_accelerators_v1` to, in bind order.
    fn binds(reqs: &[Request]) -> Vec<ObjectId> {
        reqs.iter()
            .filter(|r| r.sender == ObjectId(REGISTRY) && r.opcode == OP_REGISTRY_BIND)
            .filter_map(|r| {
                let mut rd = r.reader();
                rd.uint();
                (rd.string().as_deref() == Some("mx_accelerators_v1")).then(|| {
                    rd.uint();
                    rd.object().expect("new id")
                })
            })
            .collect()
    }

    /// The one bind of `mx_accelerators_v1`.
    fn ours(reqs: &[Request]) -> ObjectId {
        let binds = binds(reqs);
        assert_eq!(binds.len(), 1, "one bind among {reqs:?}");
        binds[0]
    }

    fn settle(f: &mut Fake) {
        f.turn();
        f.app.tick();
        f.app.flush();
    }

    fn heard(f: &Fake) -> Vec<Key> {
        f.app.resource::<Heard>().0.clone()
    }

    #[test]
    fn one_bind_for_every_key() {
        let mut f = fake(&[("mx_accelerators_v1", 1)]);
        assert!(grab_key(&mut f.app, POWER));
        assert!(grab_key(&mut f.app, RAISE));
        assert!(grab_key(&mut f.app, POWER));
        f.turn();
        let reqs = f.requests();
        let accelerators = ours(&reqs);
        let grabbed: Vec<String> = reqs
            .iter()
            .filter(|r| r.sender == accelerators && r.opcode == OP_GRAB)
            .map(|r| r.reader().string().expect("accelerator"))
            .collect();
        assert_eq!(grabbed, [POWER, RAISE]);
    }

    #[test]
    fn a_grabbed_key_is_heard_until_released() {
        let mut f = fake(&[("mx_accelerators_v1", 1)]);
        grab_key(&mut f.app, POWER);
        grab_key(&mut f.app, RAISE);
        f.turn();
        let accelerators = ours(&f.requests());
        f.send(accelerators.0, EV_GRABBED, |w| {
            w.string(POWER);
            w.uint(7);
        });
        f.send(accelerators.0, EV_GRAB_FAILED, |w| {
            w.string(RAISE);
            w.uint(1);
        });
        f.send(accelerators.0, EV_PRESSED, |w| {
            w.uint(7);
            w.uint(10);
        });
        // An action that isn't ours.
        f.send(accelerators.0, EV_PRESSED, |w| {
            w.uint(9);
            w.uint(11);
        });
        f.send(accelerators.0, EV_RELEASED, |w| {
            w.uint(7);
            w.uint(12);
        });
        settle(&mut f);
        let key = |accelerator: &str, action| Key {
            accelerator: accelerator.into(),
            action,
        };
        assert_eq!(
            heard(&f),
            [
                key(POWER, KeyAction::Grabbed),
                key(RAISE, KeyAction::Failed(1)),
                key(POWER, KeyAction::Pressed { timestamp: 10 }),
                key(POWER, KeyAction::Released { timestamp: 12 }),
            ]
        );
    }

    /// The ids ungrabbed since the last look.
    fn ungrabbed(f: &mut Fake) -> Vec<u32> {
        f.turn();
        f.requests()
            .iter()
            .filter(|r| r.opcode == OP_UNGRAB)
            .filter_map(|r| r.reader().uint())
            .collect()
    }

    #[test]
    fn a_shared_key_is_given_back_by_its_last_user() {
        let mut f = fake(&[("mx_accelerators_v1", 1)]);
        grab_key(&mut f.app, RAISE);
        grab_key(&mut f.app, RAISE);
        f.turn();
        let accelerators = ours(&f.requests());
        f.send(accelerators.0, EV_GRABBED, |w| {
            w.string(RAISE);
            w.uint(7);
        });
        settle(&mut f);
        release_key(&mut f.app, RAISE);
        assert_eq!(ungrabbed(&mut f), []);
        release_key(&mut f.app, RAISE);
        assert_eq!(ungrabbed(&mut f), [7]);
        release_key(&mut f.app, RAISE);
        assert_eq!(ungrabbed(&mut f), [], "already gone");
    }

    #[test]
    fn a_key_released_before_it_is_granted_is_given_back_when_it_is() {
        let mut f = fake(&[("mx_accelerators_v1", 1)]);
        grab_key(&mut f.app, RAISE);
        release_key(&mut f.app, RAISE);
        f.turn();
        let accelerators = ours(&f.requests());
        f.send(accelerators.0, EV_GRABBED, |w| {
            w.string(RAISE);
            w.uint(7);
        });
        settle(&mut f);
        assert_eq!(ungrabbed(&mut f), [7]);
        assert_eq!(heard(&f), [], "nobody is waiting for it");
    }

    #[test]
    fn without_the_global_nothing_is_grabbed() {
        let mut f = fake(&[("wl_seat", 9)]);
        f.requests();
        assert!(!grab_key(&mut f.app, POWER));
        f.turn();
        let sent = f.requests();
        assert!(sent.is_empty(), "requests without the global: {sent:?}");
    }

    #[test]
    fn its_own_bind_beside_toplevels() {
        let mut f = fake(&[
            ("mx_accelerators_v1", 1),
            ("mx_thumbnail_view_manager_v1", 1),
        ]);
        f.app.add_module(ToplevelsModule);
        grab_key(&mut f.app, POWER);
        f.turn();
        let accelerators = ours(&f.requests());
        f.send(accelerators.0, EV_GRABBED, |w| {
            w.string(POWER);
            w.uint(1);
        });
        settle(&mut f);
        assert_eq!(
            heard(&f),
            [Key {
                accelerator: POWER.into(),
                action: KeyAction::Grabbed
            }]
        );
    }
}
