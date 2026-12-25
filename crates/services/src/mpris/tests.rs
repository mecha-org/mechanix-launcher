use std::time::{Duration, Instant};

use mecha_wayland::prelude::*;

use super::convert::rate;
use super::players::MprisPlayers;
use super::types::{MediaPlayer, PlaybackPosition, PlaybackStatus, PlayerId, Track};

fn player(status: PlaybackStatus, rate: f64) -> MediaPlayer {
    MediaPlayer {
        id: PlayerId(BusName::try_from("org.mpris.MediaPlayer2.test".to_owned()).unwrap()),
        status,
        position: PlaybackPosition {
            at: Duration::from_secs(10),
            since: Instant::now(),
            rate,
        },
        track: Track {
            track_length: Some(Duration::from_secs(100)),
            ..Track::default()
        },
        can_seek: true,
        desktop_entry: None,
        identity: None,
        pid: None,
        played_at: None,
    }
}

fn props(entries: &[(&str, Value)]) -> PropMap {
    entries
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

#[test]
fn playing_at_rate_zero_holds_still() {
    // Firefox: status stays Playing, Rate drops to 0 when playback stops.
    let p = player(PlaybackStatus::Playing, 0.0);
    let later = p.position.since + Duration::from_secs(5);
    assert_eq!(p.position_at(later), Duration::from_secs(10));
    assert!(!p.is_advancing());
    assert_eq!(p.time_to_next_second(), None);
}

#[test]
fn position_moves_at_the_rate() {
    let p = player(PlaybackStatus::Playing, 2.0);
    let later = p.position.since + Duration::from_secs(3);
    assert_eq!(p.position_at(later), Duration::from_secs(16));
    assert!(p.time_to_next_second().unwrap() <= Duration::from_millis(500));
}

#[test]
fn paused_holds_still_at_any_rate() {
    let p = player(PlaybackStatus::Paused, 1.0);
    let later = p.position.since + Duration::from_secs(5);
    assert_eq!(p.position_at(later), Duration::from_secs(10));
    assert_eq!(p.time_to_next_second(), None);
}

#[test]
fn rate_defaults_to_one_and_clamps() {
    assert_eq!(rate(&props(&[])), 1.0);
    assert_eq!(rate(&props(&[("Rate", Value::F64(1.5))])), 1.5);
    assert_eq!(rate(&props(&[("Rate", Value::F64(0.0))])), 0.0);
    assert_eq!(rate(&props(&[("Rate", Value::F64(-1.0))])), 0.0);
    assert_eq!(rate(&props(&[("Rate", Value::F64(f64::NAN))])), 0.0);
}

#[test]
fn a_rate_change_stops_and_restarts_the_clock() {
    let mut players = MprisPlayers::default();
    players.add_player(player(PlaybackStatus::Playing, 1.0));
    let id = players.players()[0].id.clone();

    let changed = players.player_data_changed(&id, &props(&[("Rate", Value::F64(0.0))]));
    assert!(changed);
    let p = players.get(&id).unwrap();
    assert!(!p.is_advancing());
    let frozen = p.position_now();
    assert_eq!(
        p.position_at(Instant::now() + Duration::from_secs(5)),
        frozen
    );

    players.player_data_changed(&id, &props(&[("Rate", Value::F64(1.0))]));
    assert!(players.get(&id).unwrap().is_advancing());
}

#[test]
fn app_ids_prefer_the_desktop_entry_then_the_bus_name() {
    let mut p = player(PlaybackStatus::Playing, 1.0);
    p.id = PlayerId(
        BusName::try_from("org.mpris.MediaPlayer2.firefox.instance_1_354".to_owned()).unwrap(),
    );
    assert_eq!(p.app_ids(), ["firefox"]);
    p.desktop_entry = Some("org.mozilla.firefox".into());
    assert_eq!(p.app_ids(), ["org.mozilla.firefox", "firefox"]);
}

#[test]
fn played_at_stamps_start_and_stop_only() {
    let mut players = MprisPlayers::default();
    players.add_player(player(PlaybackStatus::Paused, 1.0));
    let id = players.players()[0].id.clone();
    assert_eq!(players.get(&id).unwrap().played_at, None, "never played");

    let status = |s: &str| props(&[("PlaybackStatus", Value::Str(s.into()))]);
    players.player_data_changed(&id, &status("Playing"));
    let started = players.get(&id).unwrap().played_at.unwrap();

    players.player_data_changed(&id, &status("Paused"));
    let stopped = players.get(&id).unwrap().played_at.unwrap();
    assert!(stopped >= started);

    // Paused to Stopped: never playing in between, so no new stamp.
    players.player_data_changed(&id, &status("Stopped"));
    assert_eq!(players.get(&id).unwrap().played_at, Some(stopped));
}

#[test]
fn a_player_found_playing_counts_as_played() {
    let mut players = MprisPlayers::default();
    players.add_player(player(PlaybackStatus::Playing, 1.0));
    assert!(players.players()[0].played_at.is_some());
}

/// A length of 0xFFFFFFFF ms is Bluetooth's "not known": no length, so no
/// seeking, while a real one stays.
#[test]
fn the_bluetooth_unknown_length_is_no_length() {
    let track = |micros: i64| {
        let metadata = props(&[(super::interface::LENGTH, Value::I64(micros))]);
        Track::from(&props(&[(
            super::interface::METADATA,
            Value::from(metadata),
        )]))
    };
    assert_eq!(track(4_294_967_295_000).track_length, None);
    assert_eq!(
        track(4_294_967_294_000).track_length,
        Some(Duration::from_millis(4_294_967_294))
    );

    let mut bridged = player(PlaybackStatus::Playing, 1.0);
    bridged.track = Track {
        track_id: Some(ObjectPath::try_from("/track/1".to_owned()).unwrap()),
        ..track(4_294_967_295_000)
    };
    assert!(!bridged.seekable());
}
