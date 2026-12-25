use std::path::PathBuf;
use std::time::{Duration, Instant};

use apps::{AppKey, Registry, RegistryChanged, RegistryModule};
use mecha_wayland::prelude::*;
use wayland::fake::Fake;

const MANAGER: u32 = 5;
const A: u32 = 0xff00_0000;
const B: u32 = 0xff00_0001;

const EV_TITLE: u16 = 0;
const EV_APP_ID: u16 = 1;
const EV_DONE: u16 = 5;

#[derive(Default)]
struct Changes(u32);
impl Resource for Changes {}

fn count(app: &mut App, _: &RegistryChanged) {
    app.resource_mut::<Changes>().0 += 1;
}

fn settle(f: &mut Fake) {
    f.turn();
    f.app.tick();
}

fn data_dir(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("apps-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("applications")).unwrap();
    root
}

fn fake(dir: &PathBuf) -> Fake {
    let mut f = Fake::new(
        &[("wl_seat", 9), ("zwlr_foreign_toplevel_manager_v1", 3)],
        |m| m.bind::<WlSeat>(),
    );
    f.app.add_module(ToplevelsModule);
    f.app.add_module(RegistryModule {
        data_dirs: vec![dir.clone()],
    });
    f.app.init_resource::<Changes>().system(count);
    f.turn();
    f.requests();
    f
}

fn open(f: &mut Fake, id: u32, app_id: &str, title: &str) {
    f.send(MANAGER, 0, |w| w.new_id(ObjectId(id)));
    f.send(id, EV_APP_ID, |w| w.string(app_id));
    f.send(id, EV_TITLE, |w| w.string(title));
    f.send(id, EV_DONE, |_| {});
}

fn changes(f: &Fake) -> u32 {
    f.app.resource::<Changes>().0
}

#[test]
fn registry_follows_the_window_list() {
    let dir = data_dir("windows");
    std::fs::write(
        dir.join("applications/org.notes.desktop"),
        "[Desktop Entry]\nType=Application\nName=Notes\nExec=notes\n",
    )
    .unwrap();
    let mut f = fake(&dir);
    assert!(f.app.resource::<Registry>().apps().is_empty());

    open(&mut f, A, "Org.Notes", "one");
    open(&mut f, B, "org.notes", "two");
    settle(&mut f);
    {
        let r = f.app.resource::<Registry>();
        assert_eq!(r.apps().len(), 1);
        assert_eq!(r.apps()[0].key, AppKey::Entry("org.notes.desktop".into()));
        assert_eq!(r.apps()[0].windows.len(), 2);
    }
    assert_eq!(changes(&f), 1, "one signal for the batch");

    // A title-only change regroups to the same apps: no signal.
    f.send(A, EV_TITLE, |w| w.string("renamed"));
    f.send(A, EV_DONE, |_| {});
    settle(&mut f);
    assert_eq!(changes(&f), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Turn the ring until the registry has changed `want` times; the watch's
/// read and settle timeout are what it waits on.
fn wait_for_changes(f: &mut Fake, want: u32) {
    let start = Instant::now();
    while changes(f) < want {
        assert!(start.elapsed() < Duration::from_secs(5), "no rescan");
        Ring::turn(&mut f.app);
        f.app.tick();
    }
}

fn ids(f: &Fake) -> Vec<String> {
    let registry = f.app.resource::<Registry>();
    registry.entries().iter().map(|e| e.id.clone()).collect()
}

const NOTES: &str = "[Desktop Entry]\nType=Application\nName=Notes\nExec=notes\n";

#[test]
fn installs_and_removals_rescan_once_they_settle() {
    let dir = data_dir("watch");
    let mut f = fake(&dir);
    assert_eq!(changes(&f), 0);

    std::fs::write(dir.join("applications/notes.desktop"), NOTES).unwrap();
    wait_for_changes(&mut f, 1);
    assert_eq!(ids(&f), ["notes.desktop"]);

    // A directory made after the start is found and watched by the rescan
    // its creation brings.
    std::fs::create_dir(dir.join("applications/sub")).unwrap();
    std::fs::write(
        dir.join("applications/sub/more.desktop"),
        NOTES.replace("Notes", "More"),
    )
    .unwrap();
    wait_for_changes(&mut f, 2);
    assert_eq!(ids(&f), ["sub-more.desktop", "notes.desktop"]);
    std::fs::remove_file(dir.join("applications/sub/more.desktop")).unwrap();
    wait_for_changes(&mut f, 3);
    assert_eq!(ids(&f), ["notes.desktop"]);
    std::fs::remove_dir_all(&dir).unwrap();
}
