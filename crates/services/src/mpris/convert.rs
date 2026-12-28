use std::time::{Duration, Instant};

use mecha_wayland::prelude::*;

use super::interface::{
    ART_URL, ARTIST, LENGTH, METADATA, PAUSED, PLAYBACK_STATUS, PLAYING, POSITION, RATE, TITLE,
    TRACK_ID,
};
use super::types::{PlaybackPosition, PlaybackStatus, PlayerId, Track};

impl From<BusName> for PlayerId {
    fn from(name: BusName) -> Self {
        Self(name)
    }
}

impl From<&PropMap> for PlaybackStatus {
    fn from(props: &PropMap) -> Self {
        let status: Option<String> = prop(props, PLAYBACK_STATUS);
        match status.as_deref() {
            Some(PLAYING) => PlaybackStatus::Playing,
            Some(PAUSED) => PlaybackStatus::Paused,
            _ => PlaybackStatus::Stopped,
        }
    }
}

/// The Bluetooth media profile's "length not known", 0xFFFFFFFF ms, which
/// players bridged from Bluetooth pass on as a length.
const UNKNOWN_LENGTH: Duration = Duration::from_millis(u32::MAX as u64);

impl From<&PropMap> for Track {
    fn from(props: &PropMap) -> Self {
        let Some(Ok(metadata)) = props.get_as::<PropMap>(METADATA) else {
            return Track::default();
        };
        let track = Track {
            title: prop(&metadata, TITLE),
            artists: prop(&metadata, ARTIST),
            art_url: prop(&metadata, ART_URL),
            track_length: prop::<Option<Duration>>(&metadata, LENGTH)
                .filter(|&length| length != UNKNOWN_LENGTH),
            track_id: prop(&metadata, TRACK_ID),
        };
        return track;
    }
}

impl From<&PropMap> for PlaybackPosition {
    fn from(props: &PropMap) -> Self {
        let at: Option<Duration> = prop(props, POSITION);
        PlaybackPosition {
            at: at.unwrap_or_default(),
            since: Instant::now(),
            rate: rate(props),
        }
    }
}

/// The `Rate` in `props`: 1 when absent, as the MPRIS spec defaults it;
/// clamped to 0 when negative (we don't play backwards) or NaN.
pub(super) fn rate(props: &PropMap) -> f64 {
    let rate: Option<f64> = prop(props, RATE);
    match rate {
        None => 1.0,
        Some(r) if r > 0.0 && r.is_finite() => r,
        Some(_) => 0.0,
    }
}

pub(super) trait FromPropMap {
    fn from_map(map: &PropMap, key: &str) -> Self
    where
        Self: Sized;
}

impl FromPropMap for bool {
    fn from_map(map: &PropMap, key: &str) -> Self {
        let Some(Ok(flag)) = map.get_as::<bool>(key) else {
            return false;
        };
        flag
    }
}

impl FromPropMap for Option<String> {
    fn from_map(map: &PropMap, key: &str) -> Self {
        let Some(Ok(text)) = map.get_as::<String>(key) else {
            return None;
        };
        Some(text)
    }
}

impl FromPropMap for Vec<String> {
    fn from_map(map: &PropMap, key: &str) -> Self {
        let Some(Ok(list)) = map.get_as::<Vec<String>>(key) else {
            return Vec::new();
        };
        list
    }
}

impl FromPropMap for Option<Duration> {
    fn from_map(map: &PropMap, key: &str) -> Self {
        let micros = match map.get(key)? {
            Value::I64(v) => u64::try_from(*v).ok()?,
            Value::U64(v) => *v,
            _ => return None,
        };
        Some(Duration::from_micros(micros))
    }
}

impl FromPropMap for Option<f64> {
    fn from_map(map: &PropMap, key: &str) -> Self {
        match map.get(key)? {
            Value::F64(v) => Some(*v),
            _ => None,
        }
    }
}

impl FromPropMap for Option<ObjectPath> {
    fn from_map(map: &PropMap, key: &str) -> Self {
        let Some(Ok(path)) = map.get_as::<ObjectPath>(key) else {
            return None;
        };
        Some(path)
    }
}

pub(super) fn prop<T: FromPropMap>(map: &PropMap, key: &str) -> T {
    T::from_map(map, key)
}
