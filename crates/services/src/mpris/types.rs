use mecha_wayland::prelude::*;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlayerId(pub(super) BusName);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    #[default]
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Track {
    pub title: Option<String>,
    pub artists: Vec<String>,
    pub art_url: Option<String>,
    pub track_length: Option<Duration>,
    pub track_id: Option<ObjectPath>,
}

/// Where playback was at `since`, and how fast it moves from there: track
/// time per wall time. MPRIS sends the position only on request or a
/// seek, so the rest is worked out from these.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackPosition {
    pub at: Duration,
    pub since: Instant,
    /// The player's `Rate`: 1 at normal speed, 0 when it isn't moving.
    /// Some players (Firefox) keep `PlaybackStatus` at `Playing` and only
    /// drop this to 0 when playback stops, so it decides whether the
    /// position moves, not the status alone. Never negative or NaN.
    pub rate: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaPlayer {
    pub id: PlayerId,
    pub status: PlaybackStatus,
    pub position: PlaybackPosition,
    pub track: Track,
    pub can_seek: bool,
    /// The root interface's `DesktopEntry`: the app's desktop id without
    /// `.desktop`, such as `org.mozilla.firefox`. `None` until the root
    /// interface answers, or if the player doesn't say.
    pub desktop_entry: Option<String>,
    /// The root interface's `Identity`: the app's name for people, such as
    /// `Mozilla Firefox`.
    pub identity: Option<String>,
    /// The process that owns the player's bus name, from the bus. For a
    /// browser, the browser's own process, whose windows carry it too.
    pub pid: Option<u32>,
    /// The last moment it was seen playing (advancing): when it started,
    /// or when it stopped. `None` if never since it appeared. Lets a view
    /// stay on the player that was just paused instead of jumping to
    /// another one.
    pub played_at: Option<Instant>,
}
