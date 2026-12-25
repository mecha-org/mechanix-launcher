use mecha_wayland::prelude::*;
use services::mpris::{MediaCommand, MediaPlayer, MprisPlayers, PlaybackStatus, PlayerId};

use media_widgets::time::track_text;
use media_widgets::{
    AlbumArtBuilder, AlbumArtExt, LineStyle, PlayButtonBuilder, PlayButtonExt, TrackInfoBuilder,
    TrackInfoExt,
};

use super::progress::{ProgressBuilder, ProgressExt};
use crate::style::{TextStyle, size, space, text};

pub struct PlayerUpdated(pub PlayerId);
impl Event for PlayerUpdated {}

pub struct PositionUpdated(pub PlayerId);
impl Event for PositionUpdated {}

pub struct MediaCard;

pub struct MediaCardBuilder {
    pub id: PlayerId,
    pub title: String,
    pub artist: String,
    pub art_url: Option<String>,
    pub status: PlaybackStatus,
}

impl From<&MediaPlayer> for MediaCardBuilder {
    fn from(player: &MediaPlayer) -> Self {
        let (title, artist) = track_text(&player.track);
        Self {
            id: player.id.clone(),
            title,
            artist,
            art_url: player.track.art_url.clone(),
            status: player.status,
        }
    }
}

impl Build for MediaCardBuilder {
    type Widget = MediaCard;
}

impl Widget for MediaCard {
    type Builder = MediaCardBuilder;

    fn build(b: MediaCardBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        let (x, y) = (px(space::MEDIA_PAD_X.dp()), px(space::MEDIA_PAD_Y.dp()));
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .row()
            .align_items(Align::Center)
            .width(percent(100.0))
            .shrink(0.0)
            .padding(Insets::new(y, x, y, x))
            .gap(px(space::MEDIA_GAP.dp()));
        *s.component_mut::<Paint>(me).unwrap() =
            Paint::Quad(Quad::new(s.color(ColorRole::SurfaceContainerLow)));
        // One item for the whole player: as items of their own, the seek bar
        // would keep the Left and Right that lead to the button.
        *s.component_mut::<NavItem>(me).unwrap() = NavItem(true);

        let art = s.spawn(
            me,
            AlbumArtBuilder {
                url: b.art_url,
                style: LayoutStyle::default()
                    .size(px(size::MEDIA_ART), px(size::MEDIA_ART))
                    .shrink(0.0),
                radius: size::MEDIA_ART_RADIUS,
            },
        );

        let middle = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .column()
                    .grow(1.0)
                    .shrink(1.0)
                    .min_width(px(0.0)),
            ),
        );

        let info = s.spawn(
            middle,
            TrackInfoBuilder {
                title: b.title,
                artist: b.artist,
                title_style: line_style(text::MEDIA_TITLE),
                artist_style: line_style(text::MEDIA_ARTIST),
                gap: space::MEDIA_TITLE_TO_ARTIST.dp(),
            },
        );

        let progress = s.spawn(middle, ProgressBuilder { id: b.id.clone() });

        let player = b.id.clone();
        let play = s.spawn(
            me,
            PlayButtonBuilder {
                id: b.id,
                status: b.status,
                side: size::MEDIA_BUTTON,
            },
        );

        s.on::<NavAdjust>(me, move |ctx, e| ctx.emit(*e, progress));
        // By key only: a tap plays or pauses on the button alone.
        s.on::<Clicked>(me, move |ctx, e| {
            if e.contact.is_none() {
                ctx.signal(MediaCommand::PlayPause(player.clone()));
            }
        });

        s.on::<PlayerUpdated>(me, move |ctx, e| {
            let Some(player) = ctx.resource::<MprisPlayers>().get(&e.0) else {
                return;
            };
            let (title, artist) = track_text(&player.track);
            let art_url = player.track.art_url.clone();
            let status = player.status;

            if let Some(mut n) = ctx.at(art) {
                n.set_art(art_url);
            }
            if let Some(mut n) = ctx.at(info) {
                n.set_track(title, artist);
            }
            if let Some(mut n) = ctx.at(play) {
                n.set_status(status);
            }
            if let Some(mut n) = ctx.at(progress) {
                n.refresh();
            }
        });

        // Only the position moved: refresh just the progress.
        s.on::<PositionUpdated>(me, move |ctx, _| {
            if let Some(mut n) = ctx.at(progress) {
                n.refresh();
            }
        });

        MediaCard
    }
}

fn line_style(style: TextStyle) -> LineStyle {
    LineStyle {
        variant: style.variant,
        color: style.color,
    }
}

#[cfg(test)]
mod tests {
    use mecha_wayland::dbus::BusName;

    use super::*;
    use crate::media::seek_bar::SeekBar;
    use crate::tests::responsive::app;

    #[derive(Default)]
    struct Heard {
        toggles: usize,
        steps: Vec<NavAdjust>,
    }
    impl Resource for Heard {}

    #[test]
    fn a_player_is_one_stop_that_seeks_and_plays() {
        let mut app = app();
        app.init_resource::<MprisPlayers>()
            .init_resource::<Heard>()
            .system(|app: &mut App, c: &MediaCommand| {
                if matches!(c, MediaCommand::PlayPause(_)) {
                    app.resource_mut::<Heard>().toggles += 1;
                }
            })
            .system(|app: &mut App, e: &Emitted<NavAdjust>| {
                let at_bar = |&t: &NodeId| app.widget::<SeekBar>(t).is_some();
                if e.targets.iter().any(at_bar) {
                    app.resource_mut::<Heard>().steps.push(e.event);
                }
            });
        let name = BusName::new("org.mpris.MediaPlayer2.test").unwrap();
        let style = LayoutStyle::default().size(px(540.0), px(620.0));
        let window = app.spawn(app.root(), window().layout(style)).id();
        let card = app
            .spawn(
                window,
                MediaCardBuilder {
                    id: name.into(),
                    title: "Title".into(),
                    artist: "Artist".into(),
                    art_url: None,
                    status: PlaybackStatus::Playing,
                },
            )
            .id();
        app.resource_mut::<KeyboardWindow>().0 = Some(window);
        app.signal(FocusItem(card));
        app.tick();
        app.tick();
        let key = |app: &mut App, meaning| {
            app.signal(KeyboardInput {
                meaning,
                state: KeyState::Pressed,
                modifiers: Modifiers::default(),
            });
            app.tick();
            assert_eq!(app.resource::<NavFocus>().focused(window), Some(card));
        };
        key(&mut app, KeyMeaning::Right); // Only shows the focus.
        key(&mut app, KeyMeaning::Right);
        key(&mut app, KeyMeaning::Left);
        let steps = &app.resource::<Heard>().steps;
        assert_eq!(*steps, [NavAdjust::Right, NavAdjust::Left]);
        key(&mut app, KeyMeaning::Enter);
        key(&mut app, KeyMeaning::Text(" ".into()));
        assert_eq!(app.resource::<Heard>().toggles, 2);

        let position = Point::ZERO;
        let contact = Some(ContactId::Mouse);
        app.emit(Clicked { contact, position }, card);
        app.tick();
        assert_eq!(app.resource::<Heard>().toggles, 2, "not by a tap");
    }
}
