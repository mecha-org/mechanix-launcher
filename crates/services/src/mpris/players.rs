use mecha_wayland::prelude::*;

use super::convert::{prop, rate};
use super::interface::{CAN_SEEK, METADATA, PLAYBACK_STATUS, RATE};
use super::types::{MediaPlayer, PlaybackPosition, PlaybackStatus, PlayerId, Track};
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub struct MprisPlayers {
    pub(super) players: Vec<MediaPlayer>,
}
impl Resource for MprisPlayers {}

impl MprisPlayers {
    pub fn players(&self) -> &[MediaPlayer] {
        &self.players
    }

    pub fn get(&self, id: &PlayerId) -> Option<&MediaPlayer> {
        self.players.iter().find(|p| p.id == *id)
    }

    pub(super) fn add_player(&mut self, mut player: MediaPlayer) {
        if player.is_advancing() {
            player.played_at = Some(Instant::now());
        }
        self.remove_player(&player.id);
        self.players.push(player);
    }

    pub(super) fn remove_player(&mut self, id: &PlayerId) {
        self.players.retain(|p| p.id != *id);
    }

    pub(super) fn player_data_changed(&mut self, id: &PlayerId, changed: &PropMap) -> bool {
        let Some(player) = self.players.iter_mut().find(|p| p.id == *id) else {
            return false;
        };
        let mut updated = false;
        check_and_update_changed(player, changed, PLAYBACK_STATUS, &mut updated);
        check_and_update_changed(player, changed, METADATA, &mut updated);
        check_and_update_changed(player, changed, CAN_SEEK, &mut updated);
        check_and_update_changed(player, changed, RATE, &mut updated);

        updated
    }

    pub(super) fn track_id(&self, id: &PlayerId) -> Option<ObjectPath> {
        self.get(id)?.track.track_id.clone()
    }

    /// `false` when there's no such player or nothing changed.
    pub(super) fn set_identity(
        &mut self,
        id: &PlayerId,
        desktop_entry: Option<String>,
        identity: Option<String>,
    ) -> bool {
        let Some(player) = self.players.iter_mut().find(|p| p.id == *id) else {
            return false;
        };
        if player.desktop_entry == desktop_entry && player.identity == identity {
            return false;
        }
        player.desktop_entry = desktop_entry;
        player.identity = identity;
        true
    }

    /// `false` when there's no such player or it already had `pid`.
    pub(super) fn set_pid(&mut self, id: &PlayerId, pid: u32) -> bool {
        let Some(player) = self.players.iter_mut().find(|p| p.id == *id) else {
            return false;
        };
        if player.pid == Some(pid) {
            return false;
        }
        player.pid = Some(pid);
        true
    }

    pub(super) fn set_position(&mut self, id: &PlayerId, at: Duration) -> bool {
        let Some(player) = self.players.iter_mut().find(|p| p.id == *id) else {
            return false;
        };
        player.position = PlaybackPosition {
            at,
            since: Instant::now(),
            ..player.position
        };
        true
    }
}

impl MediaPlayer {
    pub fn seekable(&self) -> bool {
        self.can_seek && self.track.track_id.is_some() && self.track.track_length.is_some()
    }

    pub fn position_now(&self) -> Duration {
        let pos = self.position_at(Instant::now());
        let Some(length) = self.track.track_length else {
            return pos;
        };
        pos.min(length)
    }

    /// Ids that may name the player's app, best first: its `DesktopEntry`,
    /// then the part of its bus name after `org.mpris.MediaPlayer2.` up to
    /// any `.instance…` suffix (`firefox`, `vlc`). For matching against
    /// installed desktop entries.
    pub fn app_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.desktop_entry.iter().cloned().collect();
        let name = self.id.0.as_str();
        if let Some(rest) = name.strip_prefix(super::interface::MPRIS_PREFIX) {
            let base = rest.split('.').next().unwrap_or(rest);
            if !base.is_empty() && !ids.iter().any(|i| i == base) {
                ids.push(base.to_owned());
            }
        }
        ids
    }

    /// Whether the position moves: playing, and at a rate above 0.
    pub fn is_advancing(&self) -> bool {
        self.status == PlaybackStatus::Playing && self.position.rate > 0.0
    }

    /// How long until the position reaches its next whole second, in wall
    /// time; `None` while it isn't moving or has reached the end.
    pub fn time_to_next_second(&self) -> Option<Duration> {
        if !self.is_advancing() {
            return None;
        }
        let pos = self.position_now();
        if self.track.track_length.is_some_and(|length| pos >= length) {
            return None;
        }
        let left = Duration::from_nanos(u64::from(1_000_000_000 - pos.subsec_nanos()));
        Some(left.div_f64(self.position.rate))
    }

    /// The position at `now`, not clamped to the track's length.
    pub(super) fn position_at(&self, now: Instant) -> Duration {
        let PlaybackPosition { at, since, rate } = self.position;
        if !self.is_advancing() {
            return at;
        }
        at.saturating_add(now.saturating_duration_since(since).mul_f64(rate))
    }

    /// Stamp `played_at` if it was playing before a change (`was`) or is
    /// now: starting and stopping both count as last seen playing.
    fn note_playing(&mut self, was: bool) {
        if was || self.is_advancing() {
            self.played_at = Some(Instant::now());
        }
    }

    /// Restart the position from where it is now, so a change of status
    /// or rate applies from now on, not since the last rebase.
    fn rebase(&mut self) {
        self.position.at = self.position_now();
        self.position.since = Instant::now();
    }
}
fn check_and_update_changed(
    player: &mut MediaPlayer,
    changed: &PropMap,
    key: &'static str,
    updated: &mut bool,
) {
    if !changed.contains_key(key) {
        return;
    }
    match key {
        PLAYBACK_STATUS => {
            player.rebase();
            let was = player.is_advancing();
            player.status = PlaybackStatus::from(changed);
            player.note_playing(was);
            *updated = true;
        }
        RATE => {
            player.rebase();
            let was = player.is_advancing();
            player.position.rate = rate(changed);
            player.note_playing(was);
            *updated = true;
        }
        METADATA => {
            player.track = Track::from(changed);
            *updated = true;
        }
        CAN_SEEK => {
            player.can_seek = prop(changed, CAN_SEEK);
            *updated = true;
        }
        _ => *updated = false,
    }
}
