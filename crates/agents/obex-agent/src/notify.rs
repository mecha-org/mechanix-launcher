//! Tells what arrived: one notification for each file, arrived or failed.
//! The button of one that arrived opens its folder.
//!
//! The launcher keeps the notifications itself, so they are added to it
//! directly, not over D-Bus.

use std::path::PathBuf;

use mecha_wayland::prelude::*;
use notifications::actions::NotificationActions;
use notifications::image::Image;
use notifications::markup::Markup;
use notifications::notification_store::NotificationStore;
use notifications::notify::{Notification, Notify, append_notifications};
use notifications::notify_signal::NotificationSignal;

use crate::folder;
use crate::signals::{FileFailed, FileReceived, Share};

/// The app the notifications are grouped under.
const APP: &str = "Bluetooth";

/// The key of the button that opens the folder.
const FOLDER: &str = "folder";

/// The files whose notification is still kept, by its ID.
#[derive(Default)]
struct Received(Vec<(u32, PathBuf)>);
impl Resource for Received {}

pub(crate) fn install(app: &mut App) {
    folder::install(app);
    app.init_resource::<Received>()
        .system(on_received)
        .system(|app: &mut App, e: &FileFailed| {
            tell(app, "Couldn't receive file", &e.name, &e.share, Vec::new());
        })
        .system(on_notification);
}

fn on_received(app: &mut App, e: &FileReceived) {
    let button = (FOLDER.into(), "Open containing folder".into());
    let id = tell(app, "File received", &e.name, &e.share, vec![button]);
    let (mut received, store) = app.query::<(ResMut<Received>, Res<NotificationStore>)>();
    received.0.retain(|(id, _)| store.get(*id).is_some());
    received.0.push((id, e.path.clone()));
}

/// The button of one of the notifications was pressed: open its folder.
fn on_notification(app: &mut App, e: &NotificationSignal) {
    let NotificationSignal::InvokeAction(id, key) = e else {
        return;
    };
    if key != FOLDER {
        return;
    }
    let path = {
        let received = app.resource::<Received>();
        let file = received.0.iter().find(|(file, _)| file == id);
        file.map(|(_, path)| path.clone())
    };
    if let Some(path) = path {
        folder::show(app, &path);
    }
}

/// Add a notification about the file `name` from `share`'s device, with
/// `buttons` by key and label; its ID.
fn tell(
    app: &mut App,
    title: &str,
    name: &str,
    share: &Share,
    buttons: Vec<(String, String)>,
) -> u32 {
    let device = share.device.as_deref().unwrap_or("an unknown device");
    let notify = Notify {
        replaces_id: None,
        notification: Notification {
            app_name: APP.into(),
            summary: title.into(),
            // Not parsed: the name is the sender's, not markup.
            body: Markup::plain(&format!("{name} from {device}")),
            image: Some(Image::Svg(assets::icons::bluetooth::DEFAULT.to_vec())),
            actions: NotificationActions::from_pairs(buttons),
            ..Notification::default()
        },
    };
    append_notifications(app, &notify)
}

#[cfg(test)]
mod tests {
    use dbus::fake::FakeBus;

    use super::*;

    fn installed() -> FakeBus {
        let mut bus = FakeBus::new();
        bus.app.init_resource::<NotificationStore>();
        install(&mut bus.app);
        bus
    }

    fn share() -> Share {
        Share {
            id: 1,
            device: Some("Pixel 9".into()),
        }
    }

    fn received(bus: &mut FakeBus, name: &str) {
        bus.app.signal(FileReceived {
            id: 0,
            share: share(),
            name: name.into(),
            path: format!("/downloads/{name}").into(),
        });
        bus.turn();
    }

    fn failed(bus: &mut FakeBus, name: &str) {
        bus.app.signal(FileFailed {
            id: 0,
            share: share(),
            name: name.into(),
        });
        bus.turn();
    }

    /// The notifications kept, oldest first.
    fn kept(bus: &FakeBus) -> Vec<(u32, Notification)> {
        let store = bus.app.resource::<NotificationStore>();
        let entries = store.entries.get(APP).into_iter().flatten();
        entries.map(|e| (e.id, e.notification.clone())).collect()
    }

    /// Their titles and texts.
    fn texts(bus: &FakeBus) -> Vec<(String, String)> {
        let text = |n: Notification| {
            let body = n.body.0.iter().map(|r| r.words.as_str()).collect();
            (n.summary, body)
        };
        kept(bus).into_iter().map(|(_, n)| text(n)).collect()
    }

    fn says(title: &str, text: &str) -> (String, String) {
        (title.into(), text.into())
    }

    /// Press `id`'s folder button; the files the file manager was asked to
    /// show.
    fn press(bus: &mut FakeBus, id: u32) -> Vec<String> {
        bus.received();
        bus.app
            .signal(NotificationSignal::InvokeAction(id, FOLDER.into()));
        bus.turn();
        let calls = bus.received();
        let shown = |m: &&Message| m.member().is_some_and(|m| m.as_str() == "ShowItems");
        calls
            .iter()
            .filter(shown)
            .flat_map(|m| m.body::<(Vec<String>, String)>().unwrap().0)
            .collect()
    }

    #[test]
    fn each_file_of_a_share_has_its_own() {
        let mut bus = installed();
        received(&mut bus, "a.jpg");
        received(&mut bus, "b.jpg");
        failed(&mut bus, "c.jpg");
        assert_eq!(
            texts(&bus),
            [
                says("File received", "a.jpg from Pixel 9"),
                says("File received", "b.jpg from Pixel 9"),
                says("Couldn't receive file", "c.jpg from Pixel 9"),
            ]
        );
    }

    #[test]
    fn it_has_the_bluetooth_icon() {
        let mut bus = installed();
        received(&mut bus, "a.jpg");
        let image = &kept(&bus)[0].1.image;
        assert!(matches!(image, Some(Image::Svg(svg)) if svg == assets::icons::bluetooth::DEFAULT));
    }

    #[test]
    fn only_a_received_file_has_the_button() {
        let mut bus = installed();
        received(&mut bus, "a.jpg");
        failed(&mut bus, "b.jpg");
        let has = |n: &Notification| n.actions.label(FOLDER).is_some();
        let buttons: Vec<bool> = kept(&bus).iter().map(|(_, n)| has(n)).collect();
        assert_eq!(buttons, [true, false]);
    }

    #[test]
    fn the_button_shows_its_own_file() {
        let mut bus = installed();
        received(&mut bus, "a.jpg");
        received(&mut bus, "b c.jpg");
        let ids: Vec<u32> = kept(&bus).iter().map(|(id, _)| *id).collect();
        assert_eq!(press(&mut bus, ids[0]), ["file:///downloads/a.jpg"]);
        assert_eq!(press(&mut bus, ids[1]), ["file:///downloads/b%20c.jpg"]);
    }

    #[test]
    fn another_apps_button_shows_nothing() {
        let mut bus = installed();
        received(&mut bus, "a.jpg");
        assert!(press(&mut bus, 99).is_empty());
    }

    #[test]
    fn a_name_is_not_markup() {
        let mut bus = installed();
        received(&mut bus, "<b>x</b>.jpg");
        assert_eq!(
            texts(&bus),
            [says("File received", "<b>x</b>.jpg from Pixel 9")]
        );
    }
}
