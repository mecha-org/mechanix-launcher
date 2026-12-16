//! Opening an app: the one way the shell does it. [`open`] decides by the
//! app's state — running, starting, or neither — and does all of it but
//! the compositor's part, bringing the window forward, which stays the
//! caller's: how a screen does that is its own, and the drawer's is
//! mocked in its tests.

use mecha_wayland::prelude::*;

use crate::{DesktopApp, LaunchId, Launches, Registry, RowIcon, ShowLaunch};

/// What [`open`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Open {
    /// The app runs: its front window, for the caller to bring forward.
    Activated(ToplevelId),
    /// It was starting: its placeholder shown again.
    Showed(LaunchId),
    /// It was started: its launch, listed and under its placeholder.
    Started(LaunchId),
}

/// Opens `entry`: the one way the shell opens an app. Running, it is
/// [`Open::Activated`] — bringing the window forward is the caller's part,
/// for how a screen does that is its own. Starting, it is [`Open::Showed`]:
/// its placeholder, again. Neither, and it is started: listed in
/// [`Launches`], under its placeholder, its unit its own to stop. The
/// systems [`placeholder::install`](crate::placeholder::install) and
/// [`starting::install`](crate::starting::install) register must have run.
pub fn open(app: &mut App, entry: &DesktopApp, icon: RowIcon) -> Open {
    if let Some(front) = running(app, &entry.id) {
        return Open::Activated(front);
    }
    if let Some(launch) = starting(app, &entry.id) {
        app.signal(ShowLaunch(launch));
        return Open::Showed(launch);
    }
    let launch = crate::placeholder::start(app, entry, icon);
    crate::starting::start(app, entry, launch);
    Open::Started(launch)
}

/// The front window of the running app of desktop id `id`.
fn running(app: &App, id: &str) -> Option<ToplevelId> {
    if !app.has_resource::<Registry>() {
        return None;
    }
    app.resource::<Registry>().running_id(id).map(|r| r.front)
}

/// The launch of the app of desktop id `id` that is starting.
fn starting(app: &App, id: &str) -> Option<LaunchId> {
    if !app.has_resource::<Launches>() {
        return None;
    }
    app.resource::<Launches>()
        .iter()
        .find(|l| l.app.id == id)
        .map(|l| l.id)
}

// helper function to bring something forward. This should be called by the
// person calling open()
pub fn bring_forward(app: &mut App, window: ToplevelId) {
    if !(app.has_resource::<Toplevels>()
        && app.has_resource::<Wayland>()
        && app.has_resource::<WlSeat>())
    {
        return;
    }

    let (toplevels, mut wl, seat) = app.query::<(Res<Toplevels>, ResMut<Wayland>, Res<WlSeat>)>();
    toplevels.activate(&mut wl, *seat, window);
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::path::PathBuf;

    use crate::{AppKey, Registry, RunningApp};

    fn entry() -> DesktopApp {
        DesktopApp {
            id: "chromium.desktop".into(),
            name: "Chromium".into(),
            exec: vec!["true".into()],
            icon: None,
            startup_wm_class: None,
            path: PathBuf::from("/usr/share/applications/chromium.desktop"),
            dbus_activatable: false,
        }
    }

    /// A registry with the fixture entry, chromium running or not.
    fn registry(running: bool) -> Registry {
        let app = running.then(|| RunningApp {
            key: AppKey::Entry("chromium.desktop".into()),
            entry: Some(0),
            windows: vec![ToplevelId::from_raw(7)],
            dialogs: Vec::new(),
            modal: false,
            pids: Vec::new(),
            front: ToplevelId::from_raw(7),
            last_used: 1,
            title: String::new(),
        });
        Registry::fixture(vec![entry()], app.into_iter().collect())
    }

    #[test]
    fn opening_starts_shows_again_or_activates() {
        let mut app = App::new();
        crate::starting::install(&mut app);
        crate::placeholder::install(&mut app);
        let icon = RowIcon::Glyph(SpriteId(0));

        // Neither running nor starting: started, under its placeholder.
        let Open::Started(launch) = open(&mut app, &entry(), icon) else {
            unreachable!("not running, not starting");
        };
        assert!(app.resource::<Launches>().get(launch).is_some());

        // Starting: its placeholder again, not a second start.
        assert_eq!(open(&mut app, &entry(), icon), Open::Showed(launch));
        assert_eq!(app.resource::<Launches>().iter().count(), 1);

        // Running: its front window, the caller's to bring forward.
        app.insert_resource(registry(true));
        assert_eq!(
            open(&mut app, &entry(), icon),
            Open::Activated(ToplevelId::from_raw(7))
        );
    }
}
