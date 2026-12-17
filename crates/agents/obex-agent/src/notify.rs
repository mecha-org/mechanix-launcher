//! Tells what arrived: one notification for each file, arrived or failed.
//! The buttons of one that arrived open it, or its folder.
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

use crate::open;
use crate::signals::{FileFailed, FileReceived, Share};

/// The app the notifications are grouped under.
const APP: &str = "Bluetooth";

/// The keys of the buttons that open the file, and its folder.
const FILE: &str = "file";
const FOLDER: &str = "folder";

/// The files whose notification is still kept, by its ID.
#[derive(Default)]
struct Received(Vec<(u32, PathBuf)>);
impl Resource for Received {}

pub(crate) fn install(app: &mut App) {
    open::install(app);
    app.init_resource::<Received>()
        .system(on_received)
        .system(|app: &mut App, e: &FileFailed| {
            tell(app, "Couldn't receive file", &e.name, &e.share, Vec::new());
        })
        .system(on_notification);
}

fn on_received(app: &mut App, e: &FileReceived) {
    let buttons = vec![
        (FILE.into(), "Open file".into()),
        (FOLDER.into(), "Open containing folder".into()),
    ];
    let id = tell(app, "File received", &e.name, &e.share, buttons);
    let (mut received, store) = app.query::<(ResMut<Received>, Res<NotificationStore>)>();
    received.0.retain(|(id, _)| store.get(*id).is_some());
    received.0.push((id, e.path.clone()));
}

/// A button of one of the notifications was pressed: open what it says.
fn on_notification(app: &mut App, e: &NotificationSignal) {
    let NotificationSignal::InvokeAction(id, key) = e else {
        return;
    };
    let path = {
        let received = app.resource::<Received>();
        let file = received.0.iter().find(|(file, _)| file == id);
        file.map(|(_, path)| path.clone())
    };
    let Some(path) = path else {
        return;
    };
    match key.as_str() {
        FILE => open::file(app, &path),
        FOLDER => open::folder(app, &path),
        _ => {}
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
    use mecha_wayland::dbus::UnixFd;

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

    /// Press `id`'s button `key`; the calls `member` made for it.
    fn press(bus: &mut FakeBus, id: u32, key: &str, member: &str) -> Vec<Message> {
        bus.received();
        bus.app
            .signal(NotificationSignal::InvokeAction(id, key.into()));
        bus.turn();
        let mut calls = bus.received();
        calls.retain(|m| m.member().is_some_and(|m| m.as_str() == member));
        calls
    }

    /// Press `id`'s folder button; the files the file manager was asked to
    /// show.
    fn press_folder(bus: &mut FakeBus, id: u32) -> Vec<String> {
        press(bus, id, FOLDER, "ShowItems")
            .iter()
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
    fn only_a_received_file_has_buttons() {
        let mut bus = installed();
        received(&mut bus, "a.jpg");
        failed(&mut bus, "b.jpg");
        let keys = |n: &Notification| -> Vec<String> {
            n.actions.buttons().map(|(key, _)| key.into()).collect()
        };
        let buttons: Vec<_> = kept(&bus).iter().map(|(_, n)| keys(n)).collect();
        assert_eq!(buttons, [vec![FILE.to_owned(), FOLDER.into()], vec![]]);
    }

    #[test]
    fn the_folder_button_shows_its_own_file() {
        let mut bus = installed();
        received(&mut bus, "a.jpg");
        received(&mut bus, "b c.jpg");
        let ids: Vec<u32> = kept(&bus).iter().map(|(id, _)| *id).collect();
        assert_eq!(press_folder(&mut bus, ids[0]), ["file:///downloads/a.jpg"]);
        assert_eq!(
            press_folder(&mut bus, ids[1]),
            ["file:///downloads/b%20c.jpg"]
        );
    }

    #[test]
    fn the_file_button_passes_the_file_to_the_portal() {
        let path = std::env::temp_dir().join(format!("obex-open-{}", std::process::id()));
        std::fs::write(&path, "a photo").unwrap();
        let mut bus = installed();
        bus.app.signal(FileReceived {
            id: 0,
            share: share(),
            name: "a.jpg".into(),
            path: path.clone(),
        });
        bus.turn();
        let id = kept(&bus)[0].0;

        let calls = press(&mut bus, id, FILE, "OpenFile");

        std::fs::remove_file(&path).unwrap();
        assert_eq!(calls.len(), 1);
        let (_, fd, _) = calls[0].body::<(String, UnixFd, PropMap)>().unwrap();
        let file = std::fs::File::from(fd.try_clone_owned().unwrap());
        assert_eq!(std::io::read_to_string(file).unwrap(), "a photo");
    }

    #[test]
    fn a_file_gone_meanwhile_is_not_opened() {
        let mut bus = installed();
        received(&mut bus, "a.jpg");
        let id = kept(&bus)[0].0;
        assert!(press(&mut bus, id, FILE, "OpenFile").is_empty());
    }

    #[test]
    fn another_apps_button_shows_nothing() {
        let mut bus = installed();
        received(&mut bus, "a.jpg");
        assert!(press_folder(&mut bus, 99).is_empty());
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
