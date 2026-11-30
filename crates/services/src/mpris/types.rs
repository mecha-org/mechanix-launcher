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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackPosition {
    pub at: Duration,
    pub since: Instant,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaPlayer {
    pub id: PlayerId,
    pub status: PlaybackStatus,
    pub position: PlaybackPosition,
    pub track: Track,
    pub can_seek: bool,
}
