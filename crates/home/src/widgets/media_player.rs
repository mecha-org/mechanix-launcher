//! A media [`ItemContent`] for a 4 × 1 slot: the active MPRIS player's
//! album art, title and artist, a progress bar with the elapsed time, and a
//! play/pause button.
//!
//! The card fills its slot. Its scale is that of the largest 4:1 box that
//! fits: in a slot at least 4:1 (a 4 × 1 slot is a little wider, for the
//! grid gaps it spans) that is the full height, the padding is the same on
//! all four sides and the text takes the extra width. In a taller slot the
//! content is centred vertically in the extra height.
//!
//! Built from the pieces in `media_widgets`, which the notification shade's
//! media cards share. The shade lists every player with a draggable seek
//! bar; this card shows one player and takes taps only: the button toggles
//! playback, and a tap on the progress bar seeks there. No press is ever
//! claimed, so page swipes and the long press into Edit mode still work
//! when they start on the card.
//!
//! The card never reads `MprisPlayers` itself: home may be built before
//! `MprisModule` installs it. The systems here read it and push a copy of
//! the active player (see [`ShowMedia`]): on every `MediaSignals`, and once
//! after a card is first laid out, so a card added while a player is
//! already up shows it straight away. Between pushes the card works out
//! the position from that copy and ticks once a second while playing.
//!
//! Off screen (another page shown, home covered, screen off, locked or
//! asleep: see [`WatchStats::watch_on_screen`]) the card does no work: the
//! tick stops, and a push only replaces the copy it keeps. Coming back, it
//! applies the latest copy once and ticks again. So a hidden card costs
//! no wakeups, no layout and no album-art decode.
//!
//! The active player is the one playing, otherwise the one that played
//! last, so pausing keeps the card on that player instead of jumping to
//! another paused one. With none ever played, the most recent to appear.
//! With no player at all, the card says so and hides the bar and button.
//!
//! A tap anywhere else on the card opens the player's app, the way an app
//! icon does (see [`OpenPlayerApp`]): brought forward if it runs, started
//! if not. Taps reach every node under the finger, so the card skips those
//! that land on the button or the progress bar.

use std::time::{Duration, Instant};

use mecha_wayland::mechanix_widgets::prelude::{Text, TextContextExt, TextVariant, text};
use mecha_wayland::prelude::*;
use media_widgets::time::{time_label, track_text};
use media_widgets::{
    AlbumArt, AlbumArtBuilder, AlbumArtExt, LineStyle, PlayButton, PlayButtonBuilder,
    PlayButtonExt, TrackInfo, TrackInfoBuilder, TrackInfoExt,
};
use services::mpris::{MediaCommand, MediaPlayer, MediaSignals, MprisPlayers};

use crate::items::HomeItem;
use crate::items::content::ItemContent;
use crate::stats::{OnScreen, WatchStats};
use crate::widgets::OpenApp;

/// Design height of the card, in design pixels: the fonts below are for
/// this height and scale with the real one.
const DESIGN_H: f32 = 88.0;
/// Design width: the scale is that of the largest box of this 4:1 ratio
/// that fits the slot.
const DESIGN_W: f32 = DESIGN_H * 4.0;
/// Padding between the card's edges and its content, as on the other
/// widgets: 8 of 88 design pixels, scaled. The art is as tall as the
/// content and the button ends the row, so this is the gap from art and
/// button to the edge.
const PADDING: f32 = 8.0;
/// Between art, text and button.
const GAP: f32 = 12.0;
/// Title to artist, and text to progress bar.
const LINE_GAP: f32 = 2.0;
/// Font sizes at `DESIGN_H`.
const TITLE_SIZE: f32 = 16.0;
const ARTIST_SIZE: f32 = 13.0;
const TIME_SIZE: f32 = 11.0;
/// Play/pause circle.
const BUTTON_SIDE: f32 = 48.0;
/// The drawn bar, and the taller strip around it that takes taps.
const BAR_H: f32 = 4.0;
const HIT_H: f32 = 16.0;
const ART_RADIUS: f32 = 4.0;

const EMPTY_TITLE: &str = "Nothing playing";
const UNKNOWN_TITLE: &str = "Unknown track";

const CARD_COLOR: ColorRole = ColorRole::SurfaceContainerLow;
const TITLE: LineStyle = LineStyle {
    variant: TextVariant::TitleMedium,
    color: ColorRole::OnSurface,
};
const ARTIST: LineStyle = LineStyle {
    variant: TextVariant::BodyMedium,
    color: ColorRole::OnSecondaryContainer,
};
const TIME_COLOR: ColorRole = ColorRole::OnSecondaryFixed;
const BAR_COLOR: ColorRole = ColorRole::SurfaceContainerHighest;
const FILL_COLOR: ColorRole = ColorRole::Primary;

/// The player a media card should show now, or `None` for none: a copy,
/// so the card can work out the position without the resource.
pub(crate) struct ShowMedia(pub(crate) Option<MediaPlayer>);
impl Event for ShowMedia {}

/// What a player says about the app it belongs to.
#[derive(Debug, Clone, Default)]
pub(crate) struct PlayerApp {
    /// The process owning its bus name.
    pub(crate) pid: Option<u32>,
    /// [`MediaPlayer::app_ids`], best first.
    pub(crate) ids: Vec<String>,
    /// Its `Identity`, a display name.
    pub(crate) identity: Option<String>,
}

impl From<&MediaPlayer> for PlayerApp {
    fn from(player: &MediaPlayer) -> Self {
        PlayerApp {
            pid: player.pid,
            ids: player.app_ids(),
            identity: player.identity.clone(),
        }
    }
}

/// Open the app of the player a card shows.
pub(crate) struct OpenPlayerApp(pub(crate) PlayerApp);
impl Signal for OpenPlayerApp {}

/// The entry `player` belongs to, and which rule found it, trying in turn:
/// 1. the running app whose windows belong to its process;
/// 2. the app id in its process's systemd unit (`unit_app`), set when the
///    shell or a portal started it;
/// 3. its app ids, as a window's app id is matched;
/// 4. its `Identity` against the entries' names.
///
/// `running` is each running app's entry and the processes of its windows.
fn find_entry(
    entries: &[apps::DesktopApp],
    running: &[(Option<usize>, Vec<u32>)],
    unit_app: Option<&str>,
    player: &PlayerApp,
) -> Option<(usize, &'static str)> {
    let by_window = player.pid.and_then(|pid| {
        running
            .iter()
            .find(|(_, pids)| pids.contains(&pid))
            .and_then(|(entry, _)| *entry)
    });
    let by_unit = || unit_app.and_then(|id| apps::match_entry(id, entries));
    let by_id = || {
        player
            .ids
            .iter()
            .find_map(|id| apps::match_entry(id, entries))
    };
    let by_name = || {
        let name = player.identity.as_deref()?.to_lowercase();
        entries.iter().position(|e| e.name.to_lowercase() == name)
    };
    by_window
        .map(|i| (i, "window process"))
        .or_else(|| by_unit().map(|i| (i, "process unit")))
        .or_else(|| by_id().map(|i| (i, "app id")))
        .or_else(|| by_name().map(|i| (i, "identity")))
}

/// Find the installed app `player` belongs to (see [`find_entry`]), and
/// open it as its app icon would. Nothing when none matches.
pub(crate) fn open_player_app(app: &mut App, e: &OpenPlayerApp) {
    if !app.has_resource::<apps::Registry>() {
        return;
    }
    let player = &e.0;
    let unit_app = player
        .pid
        .and_then(apps::unit_of)
        .and_then(|unit| apps::unit_app_id(&unit));
    let found = {
        let registry = app.resource::<apps::Registry>();
        let running: Vec<(Option<usize>, Vec<u32>)> = registry
            .apps()
            .iter()
            .map(|a| (a.entry, a.pids.clone()))
            .collect();
        let entries = registry.entries();
        find_entry(entries, &running, unit_app.as_deref(), player)
            .map(|(i, rule)| (entries[i].clone(), rule))
    };
    let Some((entry, rule)) = found else {
        tracing::info!(
            ?player,
            ?unit_app,
            "media: no installed app for this player"
        );
        return;
    };
    tracing::info!(?player, entry = %entry.id, rule, "media: opening the player's app");
    let dirs = apps::host_sources().1;
    let file = entry.icon.as_deref().and_then(|name| dirs.find(name));
    let icon = if app.has_resource::<apps::IconCache>() {
        let (mut atlas, mut cache) = app.query::<(ResMut<Atlas>, ResMut<apps::IconCache>)>();
        cache.get(&mut atlas, file.as_ref())
    } else {
        return;
    };
    app.signal(OpenApp { entry, icon });
}

/// Whether `point` lies inside `rect`.
fn contains(rect: Rect, point: Point) -> bool {
    rect.x() <= point.x
        && point.x < rect.x() + rect.width()
        && rect.y() <= point.y
        && point.y < rect.y() + rect.height()
}

/// Push the active player to every media card.
pub(crate) fn on_media_signal(app: &mut App, _: &MediaSignals) {
    let cards: Vec<NodeId> = app
        .widgets::<MediaCard>()
        .map(|(id, card)| {
            card.seeded = true;
            id
        })
        .collect();
    push(app, cards);
}

/// Push the active player to cards that have never had one, once the
/// player list exists.
pub(crate) fn seed_media(app: &mut App, _: &LayoutDone) {
    if !app.has_resource::<MprisPlayers>() {
        return;
    }
    let cards: Vec<NodeId> = app
        .widgets::<MediaCard>()
        .filter(|(_, card)| !card.seeded)
        .map(|(id, card)| {
            card.seeded = true;
            id
        })
        .collect();
    push(app, cards);
}

fn push(app: &mut App, cards: Vec<NodeId>) {
    if cards.is_empty() || !app.has_resource::<MprisPlayers>() {
        return;
    }
    let players = app.resource::<MprisPlayers>().players();
    let seen: Vec<(bool, Option<Instant>)> = players
        .iter()
        .map(|p| (p.is_advancing(), p.played_at))
        .collect();
    let player = active_index(&seen).map(|i| players[i].clone());
    app.emit(ShowMedia(player), cards);
}

/// Which player to show, from each one's (playing now, last seen playing):
/// one playing, the latest to start if several; otherwise the one that
/// played last; otherwise, none having played, the last in the list, the
/// most recent to appear. `None` when there are none.
fn active_index(players: &[(bool, Option<Instant>)]) -> Option<usize> {
    // `max_by_key` keeps the last of equal keys, which is the latest to
    // appear; `None` sorts before any time, `false` before `true`.
    players
        .iter()
        .enumerate()
        .max_by_key(|(_, seen)| **seen)
        .map(|(i, _)| i)
}

/// The card's scale in a `width` × `height` slot: that of the largest
/// `DESIGN_W` × `DESIGN_H` box that fits.
fn card_scale(width: f32, height: f32) -> f32 {
    (width / DESIGN_W).min(height / DESIGN_H)
}

/// Where a tap at `x` on a bar spanning `left .. left + width` seeks to.
/// `None` when the length is unknown or the bar has no width.
fn seek_target(x: f32, left: f32, width: f32, length: Option<Duration>) -> Option<Duration> {
    let length = length.filter(|l| !l.is_zero())?;
    if width.is_nan() || width <= 0.0 {
        return None;
    }
    let fraction = ((x - left) / width).clamp(0.0, 1.0);
    Some(length.mul_f32(fraction))
}

/// How far `player` is through its track, in `0.0..=1.0`; 0 when the
/// length is unknown.
fn progress_share(player: &MediaPlayer) -> f32 {
    let Some(length) = player.track.track_length.filter(|l| !l.is_zero()) else {
        return 0.0;
    };
    (player.position_now().as_secs_f32() / length.as_secs_f32()).clamp(0.0, 1.0)
}

/// The home-screen media widget.
pub struct MediaWidget;

impl ItemContent for MediaWidget {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        // No position, no size, no insets on the root: HomeItem assigns the
        // outer box after this returns. The card fills it.
        let root = s.spawn(parent, div().style(LayoutStyle::default().row()));
        s.spawn(root, MediaCardBuilder);
        root
    }
}

/// What the card shows, so a push writes only what changed.
#[derive(PartialEq)]
struct Shown {
    title: String,
    artist: String,
}

pub(crate) struct MediaCard {
    /// The last player pushed, if any.
    player: Option<MediaPlayer>,
    /// A player list has been pushed at least once.
    seeded: bool,
    /// Can be seen now. Starts false: the stats hub says otherwise after
    /// the first layout.
    on_screen: bool,
    /// `player` changed while off screen and isn't drawn yet.
    stale: bool,
    art: Handle<AlbumArt>,
    info: Handle<TrackInfo>,
    /// The bar and time, hidden with no player.
    progress: Handle<Div>,
    fill: Handle<Div>,
    time: Handle<Text>,
    /// Holds the button, spawned with the first player: it needs an id.
    button_slot: Handle<Div>,
    button: Option<Handle<PlayButton>>,
    timer: TimerId,
    shown: Shown,
    fill_share: f32,
    label: String,
    scale: f32,
}

pub(crate) struct MediaCardBuilder;

impl Build for MediaCardBuilder {
    type Widget = MediaCard;
}

impl Widget for MediaCard {
    type Builder = MediaCardBuilder;

    fn build(_: MediaCardBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .row()
            .align_items(Align::Center)
            .width(percent(100.0))
            .height(percent(100.0))
            .shrink(0.0)
            // Set from the scale once laid out: see `OnChanged` below.
            .padding_all(px(PADDING))
            .gap(px(GAP));
        let card = s.color(CARD_COLOR);
        *s.component_mut::<Paint>(me).unwrap() = Paint::Quad(Quad::new(card));

        let art = s.spawn(
            me,
            AlbumArtBuilder {
                url: None,
                style: LayoutStyle::default()
                    .height(px(DESIGN_H - 2.0 * PADDING))
                    .aspect_ratio(1.0)
                    .shrink(0.0),
                radius: ART_RADIUS,
            },
        );

        let middle = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .column()
                    .justify(Justify::Center)
                    .grow(1.0)
                    .shrink(1.0)
                    .min_width(px(0.0))
                    .gap(px(LINE_GAP)),
            ),
        );
        let info = s.spawn(
            middle,
            TrackInfoBuilder {
                title: EMPTY_TITLE.to_owned(),
                artist: String::new(),
                title_style: TITLE,
                artist_style: ARTIST,
                gap: LINE_GAP,
            },
        );

        let progress = s.spawn(
            middle,
            div().style(
                LayoutStyle::default()
                    .column()
                    .width(percent(100.0))
                    .min_width(px(0.0))
                    .display(Display::Hidden),
            ),
        );
        // The bar is thin; the strip around it is what takes the tap.
        let hit = s.spawn(
            progress,
            div().style(
                LayoutStyle::default()
                    .column()
                    .justify(Justify::Center)
                    .width(percent(100.0))
                    .height(px(HIT_H)),
            ),
        );
        let bar = s.spawn(
            hit,
            div().style(
                LayoutStyle::default()
                    .relative()
                    .width(percent(100.0))
                    .height(px(BAR_H)),
            ),
        );
        let bar_color = s.color(BAR_COLOR);
        *s.component_mut::<Paint>(bar).unwrap() =
            Paint::Quad(Quad::new(bar_color).radius(BAR_H / 2.0));
        let fill = s.spawn(bar, div().style(fill_style(0.0)));
        let fill_color = s.color(FILL_COLOR);
        *s.component_mut::<Paint>(fill).unwrap() =
            Paint::Quad(Quad::new(fill_color).radius(BAR_H / 2.0));
        let time = s.spawn(
            progress,
            text("")
                .variant(TextVariant::LabelMedium)
                .size(TIME_SIZE)
                .color(TIME_COLOR)
                .max_lines(1),
        );

        let button_slot = s.spawn(
            me,
            div().style(LayoutStyle::default().shrink(0.0).display(Display::Hidden)),
        );

        s.on::<ShowMedia>(me, |ctx, e| {
            ctx.me().player = e.0.clone();
            if ctx.me().on_screen {
                show(ctx);
            } else {
                ctx.me().stale = true;
            }
        });

        s.watch_on_screen(me, |ctx, &OnScreen(shown)| {
            ctx.me().on_screen = shown;
            if !shown {
                let timer = ctx.me().timer;
                ctx.cancel_timer(timer);
            } else if ctx.me().stale {
                show(ctx);
            } else {
                refresh_progress(ctx);
            }
        });

        s.on::<Clicked>(hit, move |ctx, e| {
            let Some(player) = ctx.me().player.as_ref() else {
                return;
            };
            if !player.seekable() {
                return;
            }
            let (id, length) = (player.id.clone(), player.track.track_length);
            let Some(rect) = ctx
                .at(hit)
                .and_then(|n| n.component::<ComputedLayout>().map(|l| l.rect))
            else {
                return;
            };
            let Some(at) = seek_target(e.position.x, rect.x(), rect.width(), length) else {
                return;
            };
            ctx.signal(MediaCommand::SetPosition(id, at));
        });

        // Anywhere but the controls: open the player's app.
        s.on::<Clicked>(me, move |ctx, e| {
            let Some(player) = ctx.me().player.as_ref().map(PlayerApp::from) else {
                return;
            };
            let slot = ctx.me().button_slot;
            let on_control = [hit, slot].into_iter().any(|node| {
                ctx.at(node)
                    .and_then(|n| n.component::<ComputedLayout>().map(|l| l.rect))
                    .is_some_and(|rect| contains(rect, e.position))
            });
            tracing::debug!(on_control, ?player, "media: card tapped");
            if !on_control {
                ctx.signal(OpenPlayerApp(player));
            }
        });

        // The slot sizes the card; padding, art and fonts follow its scale.
        // None of them feeds back into the card's size, so this can't loop.
        s.on::<OnChanged<ComputedLayout>>(me, move |ctx, _| {
            let Some(rect) = ctx
                .at(me)
                .and_then(|n| n.component::<ComputedLayout>().map(|l| l.rect))
            else {
                return;
            };
            let scale = card_scale(rect.width(), rect.height());
            if !(scale > 0.0 && scale.is_finite()) || scale == ctx.me().scale {
                return;
            }
            ctx.me().scale = scale;
            let padding = PADDING * scale;
            ctx.set_padding(Insets::all(px(padding)));
            if let Some(mut n) = ctx.at(art) {
                n.set_height(px(DESIGN_H * scale - 2.0 * padding));
            }
            if let Some(mut n) = ctx.at(info) {
                n.set_text_sizes(TITLE_SIZE * scale, ARTIST_SIZE * scale);
            }
            if let Some(mut n) = ctx.at(time) {
                n.set_size(TIME_SIZE * scale);
            }
        });

        let on_tick = |ctx: &mut Context<'_, MediaCard>, _: &Timeout| refresh_progress(ctx);
        let timer = s.add_timeout(Duration::MAX, on_tick);

        MediaCard {
            player: None,
            seeded: false,
            on_screen: false,
            stale: false,
            art,
            info,
            progress,
            fill,
            time,
            button_slot,
            button: None,
            timer,
            shown: Shown {
                title: EMPTY_TITLE.to_owned(),
                artist: String::new(),
            },
            fill_share: 0.0,
            label: String::new(),
            scale: 0.0,
        }
    }
}

/// Draw the player the card holds, or the empty state, writing only what
/// changed. Only while on screen.
fn show(ctx: &mut Context<'_, MediaCard>) {
    ctx.me().stale = false;
    let player = ctx.me().player.clone();
    let shown = match &player {
        Some(p) => {
            let (title, artist) = track_text(&p.track);
            let title = if title.is_empty() {
                UNKNOWN_TITLE.to_owned()
            } else {
                title
            };
            Shown { title, artist }
        }
        None => Shown {
            title: EMPTY_TITLE.to_owned(),
            artist: String::new(),
        },
    };
    if shown != ctx.me().shown {
        let info = ctx.me().info;
        if let Some(mut n) = ctx.at(info) {
            n.set_track(shown.title.clone(), shown.artist.clone());
        }
        ctx.me().shown = shown;
    }

    let art = ctx.me().art;
    let art_url = player.as_ref().and_then(|p| p.track.art_url.clone());
    if let Some(mut n) = ctx.at(art) {
        n.set_art(art_url);
    }

    let display = if player.is_some() {
        Display::Flex
    } else {
        Display::Hidden
    };
    let (progress, slot) = (ctx.me().progress, ctx.me().button_slot);
    for node in [progress, slot] {
        if let Some(mut n) = ctx.at(node) {
            n.set_display(display);
        }
    }

    if let Some(p) = &player {
        match ctx.me().button {
            Some(button) => {
                if let Some(mut n) = ctx.at(button) {
                    n.set_player(p.id.clone());
                    n.set_status(p.status);
                }
            }
            None => {
                let button = ctx.spawn(
                    slot,
                    PlayButtonBuilder {
                        id: p.id.clone(),
                        status: p.status,
                        side: BUTTON_SIDE,
                    },
                );
                ctx.me().button = Some(button);
            }
        }
    }

    refresh_progress(ctx);
}

/// Bring the bar and time up to the player's position now, and tick again
/// at the next whole second while it plays.
fn refresh_progress(ctx: &mut Context<'_, MediaCard>) {
    let timer = ctx.me().timer;
    if !ctx.me().on_screen {
        ctx.cancel_timer(timer);
        return;
    }
    let Some(player) = ctx.me().player.as_ref() else {
        ctx.cancel_timer(timer);
        return;
    };
    let share = progress_share(player);
    let label = time_label(player.position_now(), player.track.track_length);
    let wait = player.time_to_next_second();

    if share != ctx.me().fill_share {
        ctx.me().fill_share = share;
        let fill = ctx.me().fill;
        if let Some(mut n) = ctx.at(fill) {
            n.set_style(fill_style(share));
        }
    }
    if label != ctx.me().label {
        let time = ctx.me().time;
        if let Some(mut n) = ctx.at(time) {
            n.set_text(label.clone());
        }
        ctx.me().label = label;
    }

    match wait {
        Some(wait) => ctx.start_timer_for(timer, wait),
        None => ctx.cancel_timer(timer),
    };
}

/// The played part of the bar: `share` of its width, from the left.
fn fill_style(share: f32) -> LayoutStyle {
    LayoutStyle::default()
        .absolute()
        .inset(Insets::new(px(0.0), auto(), px(0.0), px(0.0)))
        .width(percent(share * 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn active_prefers_playing_then_last_played_then_latest() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(1);
        let t2 = t0 + Duration::from_secs(2);

        assert_eq!(active_index(&[]), None);
        // Never played: the most recent to appear.
        assert_eq!(active_index(&[(false, None), (false, None)]), Some(1));
        // Playing wins over any paused one, however recent.
        assert_eq!(
            active_index(&[(true, Some(t0)), (false, Some(t2))]),
            Some(0)
        );
        // Video paused at t2 after music paused at t1: stay on the video,
        // even though the music player is later in the list.
        assert_eq!(
            active_index(&[(false, Some(t2)), (false, Some(t1))]),
            Some(0)
        );
        // Of two playing, the latest to start.
        assert_eq!(active_index(&[(true, Some(t2)), (true, Some(t1))]), Some(0));
        // One that played beats one that never did.
        assert_eq!(active_index(&[(false, Some(t0)), (false, None)]), Some(0));
    }

    #[test]
    fn seek_target_maps_and_clamps() {
        let length = Some(Duration::from_secs(100));
        assert_eq!(
            seek_target(50.0, 0.0, 200.0, length),
            Some(Duration::from_secs(25))
        );
        assert_eq!(
            seek_target(110.0, 10.0, 100.0, length),
            Some(Duration::from_secs(100))
        );
        assert_eq!(seek_target(-5.0, 0.0, 100.0, length), Some(Duration::ZERO));
        assert_eq!(seek_target(500.0, 0.0, 100.0, length), length);
    }

    /// A card under a page that can be hidden, in an app with what the
    /// card needs: layout, theme, timers, fonts, stats and the art cache.
    struct Ui {
        app: App,
        page: NodeId,
        card: NodeId,
    }

    impl Ui {
        fn new() -> Self {
            use mecha_wayland::mechanix_widgets::prelude::FontBook;

            let mut app = App::new();
            app.add_module(LayoutModule)
                .add_module(PaintModule)
                .add_module(WindowModule)
                .add_module(InteractivityModule)
                .add_module(MechanixTheme::dark())
                .init_resource::<Timers>()
                .insert_resource(Atlas::new());
            let font = app
                .resource_mut::<Atlas>()
                .add_font(assets::fonts::GEIST_MONO)
                .unwrap();
            app.insert_resource(FontBook::new(font));
            let root = app.root();
            let window = app
                .spawn(
                    root,
                    window().layout(LayoutStyle::default().size(px(400.0), px(100.0))),
                )
                .id();
            crate::stats::install(&mut app, window);
            media_widgets::install(&mut app);
            let page = app.spawn(window, div()).id();
            let card = app.spawn(page, MediaCardBuilder).id();
            app.tick();
            Ui { app, page, card }
        }

        fn card(&self) -> &MediaCard {
            self.app.widget::<MediaCard>(self.card).unwrap()
        }

        fn set_page_display(&mut self, display: Display) {
            self.app
                .component_mut::<LayoutStyle>(self.page)
                .unwrap()
                .display = display;
            self.app.tick();
        }
    }

    #[test]
    fn hidden_card_defers_pushes_until_shown() {
        let mut ui = Ui::new();
        assert!(ui.card().on_screen, "told after the first layout");

        ui.set_page_display(Display::Hidden);
        assert!(!ui.card().on_screen);
        assert!(!ui.app.resource::<Timers>().is_running(ui.card().timer));

        ui.app.emit(ShowMedia(None), ui.card);
        ui.app.tick();
        assert!(ui.card().stale, "a push while hidden waits");

        ui.set_page_display(Display::Flex);
        assert!(ui.card().on_screen);
        assert!(!ui.card().stale, "drawn on coming back");
    }

    /// The desktop ids of the apps opened, in order.
    #[derive(Default)]
    struct Opened(Vec<String>);
    impl Resource for Opened {}

    fn installed(id: &str, exec: &str) -> apps::DesktopApp {
        apps::DesktopApp {
            id: id.to_owned(),
            name: id.to_owned(),
            exec: vec![exec.to_owned()],
            icon: None,
            startup_wm_class: None,
            path: std::path::PathBuf::new(),
            dbus_activatable: false,
        }
    }

    fn opened_for(ids: &[&str]) -> Vec<String> {
        let mut app = App::new();
        app.insert_resource(Atlas::new());
        let cache = apps::IconCache::new(&mut app.resource_mut::<Atlas>());
        app.insert_resource(cache);
        app.insert_resource(apps::Registry::fixture(
            vec![
                installed("org.mozilla.firefox.desktop", "firefox"),
                installed("vlc.desktop", "vlc"),
            ],
            Vec::new(),
        ));
        app.init_resource::<Opened>();
        app.system(open_player_app)
            .system(|app: &mut App, e: &OpenApp| {
                let id = e.entry.id.clone();
                app.resource_mut::<Opened>().0.push(id);
            });
        app.signal(OpenPlayerApp(PlayerApp {
            ids: ids.iter().map(|&i| i.to_owned()).collect(),
            ..PlayerApp::default()
        }));
        app.flush();
        app.flush();
        std::mem::take(&mut app.resource_mut::<Opened>().0)
    }

    #[test]
    fn player_app_found_by_desktop_entry_then_bus_name() {
        assert_eq!(
            opened_for(&["org.mozilla.firefox", "firefox"]),
            ["org.mozilla.firefox.desktop"]
        );
        // No DesktopEntry: the bus name's `firefox` matches by command.
        assert_eq!(opened_for(&["firefox"]), ["org.mozilla.firefox.desktop"]);
        assert_eq!(opened_for(&["vlc"]), ["vlc.desktop"]);
        assert!(opened_for(&["spotify"]).is_empty(), "nothing installed");
    }

    #[test]
    fn find_entry_tries_process_then_unit_then_ids_then_name() {
        let mut angelfish = installed("org.kde.angelfish.desktop", "angelfish");
        angelfish.name = "Angelfish".to_owned();
        let entries = [installed("vlc.desktop", "vlc"), angelfish];
        // A QtWebEngine player whose ids name no installed app.
        let player = PlayerApp {
            pid: Some(42),
            ids: vec!["chromium".to_owned()],
            identity: Some("angelfish".to_owned()),
        };
        let found = |running: &[(Option<usize>, Vec<u32>)], unit: Option<&str>| {
            find_entry(&entries, running, unit, &player)
        };

        let running = [(Some(0), vec![7]), (Some(1), vec![42])];
        assert_eq!(found(&running, None), Some((1, "window process")));
        assert_eq!(
            found(&[], Some("org.kde.angelfish")),
            Some((1, "process unit"))
        );
        assert_eq!(found(&[], None), Some((1, "identity")));

        let nothing = PlayerApp::default();
        assert_eq!(find_entry(&entries, &[], None, &nothing), None);
        let by_id = PlayerApp {
            ids: vec!["vlc".to_owned()],
            ..PlayerApp::default()
        };
        assert_eq!(find_entry(&entries, &[], None, &by_id), Some((0, "app id")));
    }

    #[test]
    fn contains_excludes_far_edges() {
        let rect = Rect::new(10.0, 10.0, 20.0, 10.0);
        assert!(contains(rect, Point::new(10.0, 10.0)));
        assert!(contains(rect, Point::new(29.9, 19.9)));
        assert!(!contains(rect, Point::new(30.0, 15.0)));
        assert!(!contains(rect, Point::new(15.0, 9.9)));
    }

    #[test]
    fn card_scale_fits_a_4_by_1_box() {
        // Wider than 4:1, as a 4 × 1 slot with its gaps: the height decides.
        assert_eq!(card_scale(4.3 * DESIGN_H * 2.0, DESIGN_H * 2.0), 2.0);
        // Taller than 4:1: the width decides.
        assert_eq!(card_scale(DESIGN_W, DESIGN_H * 3.0), 1.0);
    }

    #[test]
    fn seek_target_needs_length_and_width() {
        assert_eq!(seek_target(5.0, 0.0, 10.0, None), None);
        assert_eq!(seek_target(5.0, 0.0, 10.0, Some(Duration::ZERO)), None);
        assert_eq!(
            seek_target(5.0, 0.0, 0.0, Some(Duration::from_secs(1))),
            None
        );
    }
}
