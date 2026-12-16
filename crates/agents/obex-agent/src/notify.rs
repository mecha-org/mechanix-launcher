//! Tells what arrived: one notification for each [`Share`], changed as
//! its files arrive or fail.
//!
//! The launcher keeps the notifications itself, so they are added to it
//! directly, not over D-Bus.

use mecha_wayland::prelude::*;
use notifications::markup::Markup;
use notifications::notify::{Notification, Notify, append_notifications};

use crate::signals::{FileFailed, FileReceived, Share};

/// The app the notifications are grouped under.
const APP: &str = "Bluetooth";

/// The share last told of.
struct Told {
    share: Share,
    /// Its notification.
    id: Option<u32>,
    received: Vec<String>,
    /// Each name once: a sender may try a file again.
    failed: Vec<String>,
}

#[derive(Default)]
struct Last(Option<Told>);
impl Resource for Last {}

pub(crate) fn install(app: &mut App) {
    app.init_resource::<Last>()
        .system(|app: &mut App, e: &FileReceived| {
            tell(app, &e.share, |told| {
                told.failed.retain(|name| *name != e.name);
                told.received.push(e.name.clone());
            });
        })
        .system(|app: &mut App, e: &FileFailed| {
            tell(app, &e.share, |told| {
                if !told.failed.contains(&e.name) {
                    told.failed.push(e.name.clone());
                }
            });
        });
}

/// Apply `change` to what `share` is told to have done, and show it.
fn tell(app: &mut App, share: &Share, change: impl FnOnce(&mut Told)) {
    let notify = {
        let mut last = app.resource_mut::<Last>();
        if last.0.as_ref().is_none_or(|told| told.share != *share) {
            last.0 = None;
        }
        let told = last.0.get_or_insert_with(|| Told {
            share: share.clone(),
            id: None,
            received: Vec::new(),
            failed: Vec::new(),
        });
        change(told);
        let (summary, body) = words(told);
        Notify {
            replaces_id: told.id,
            notification: Notification {
                app_name: APP.into(),
                summary,
                // Not parsed: the names are the sender's, not markup.
                body: Markup::plain(&body),
                ..Notification::default()
            },
        }
    };
    // A new one if the user dismissed the last.
    let id = append_notifications(app, &notify);
    if let Some(told) = app.resource_mut::<Last>().0.as_mut() {
        told.id = Some(id);
    }
}

/// The notification's title and text.
fn words(told: &Told) -> (String, String) {
    let device = told.share.device.as_deref().unwrap_or("an unknown device");
    let files = |n: usize| {
        if n == 1 {
            "file".to_owned()
        } else {
            format!("{n} files")
        }
    };
    let (title, names) = match (told.received.as_slice(), told.failed.as_slice()) {
        ([], failed) => (format!("Couldn't receive {}", files(failed.len())), failed),
        ([_], _) => ("File received".into(), told.received.as_slice()),
        (received, _) => (format!("{} received", files(received.len())), received),
    };
    let mut text = match names {
        [name] => format!("{name} from {device}"),
        _ => format!("From {device}"),
    };
    if !told.received.is_empty() && !told.failed.is_empty() {
        text += &format!(", {} failed", told.failed.len());
    }
    (title, text)
}

#[cfg(test)]
mod tests {
    use notifications::notification_store::NotificationStore;

    use super::*;

    fn installed() -> App {
        let mut app = App::new();
        app.init_resource::<NotificationStore>();
        install(&mut app);
        app
    }

    fn share(id: u64) -> Share {
        Share {
            id,
            device: Some("Pixel 9".into()),
        }
    }

    fn received(app: &mut App, share: Share, name: &str) {
        app.signal(FileReceived {
            id: 0,
            share,
            name: name.into(),
            path: name.into(),
        });
        app.tick();
    }

    fn failed(app: &mut App, share: Share, name: &str) {
        app.signal(FileFailed {
            id: 0,
            share,
            name: name.into(),
        });
        app.tick();
    }

    /// The notifications kept, oldest first: title and text.
    fn kept(app: &App) -> Vec<(String, String)> {
        let store = app.resource::<NotificationStore>();
        let Some(entries) = store.entries.get(APP) else {
            return Vec::new();
        };
        entries
            .iter()
            .map(|e| {
                let n = &e.notification;
                let body = n.body.0.iter().map(|r| r.words.as_str()).collect();
                (n.summary.clone(), body)
            })
            .collect()
    }

    fn says(title: &str, text: &str) -> (String, String) {
        (title.into(), text.into())
    }

    #[test]
    fn one_file_is_told_by_name() {
        let mut app = installed();
        received(&mut app, share(1), "photo.jpg");
        assert_eq!(
            kept(&app),
            vec![says("File received", "photo.jpg from Pixel 9")]
        );
    }

    #[test]
    fn a_share_keeps_one_notification() {
        let mut app = installed();
        for name in ["a.jpg", "b.jpg", "c.jpg"] {
            received(&mut app, share(1), name);
        }
        assert_eq!(kept(&app), vec![says("3 files received", "From Pixel 9")]);
        failed(&mut app, share(1), "d.jpg");
        assert_eq!(
            kept(&app),
            vec![says("3 files received", "From Pixel 9, 1 failed")]
        );
    }

    #[test]
    fn another_share_has_its_own() {
        let mut app = installed();
        received(&mut app, share(1), "a.jpg");
        received(&mut app, share(2), "b.jpg");
        assert_eq!(
            kept(&app),
            vec![
                says("File received", "a.jpg from Pixel 9"),
                says("File received", "b.jpg from Pixel 9"),
            ]
        );
    }

    #[test]
    fn a_file_tried_again_fails_once_and_may_arrive() {
        let mut app = installed();
        failed(&mut app, share(1), "a.jpg");
        failed(&mut app, share(1), "a.jpg");
        assert_eq!(
            kept(&app),
            vec![says("Couldn't receive file", "a.jpg from Pixel 9")]
        );
        failed(&mut app, share(1), "b.jpg");
        assert_eq!(
            kept(&app),
            vec![says("Couldn't receive 2 files", "From Pixel 9")]
        );
        received(&mut app, share(1), "a.jpg");
        assert_eq!(
            kept(&app),
            vec![says("File received", "a.jpg from Pixel 9, 1 failed")]
        );
    }

    #[test]
    fn a_dismissed_notification_comes_back_for_the_next_file() {
        let mut app = installed();
        received(&mut app, share(1), "a.jpg");
        app.resource_mut::<NotificationStore>().drain();
        received(&mut app, share(1), "b.jpg");
        assert_eq!(kept(&app), vec![says("2 files received", "From Pixel 9")]);
    }

    #[test]
    fn a_name_is_not_markup() {
        let mut app = installed();
        received(&mut app, share(1), "<b>x</b>.jpg");
        assert_eq!(
            kept(&app),
            vec![says("File received", "<b>x</b>.jpg from Pixel 9")]
        );
    }
}
