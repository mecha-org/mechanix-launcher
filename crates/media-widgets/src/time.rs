//! Text a media card shows for a track and its position.

use std::time::Duration;

use services::mpris::Track;

/// `pos / length` as `m:ss / m:ss`, or just `m:ss` when the length is
/// unknown.
pub fn time_label(pos: Duration, length: Option<Duration>) -> String {
    let Some(length) = length else {
        return mmss(pos);
    };
    format!("{} / {}", mmss(pos), mmss(length))
}

/// Minutes and zero-padded seconds: `3:07`, `61:00`.
pub fn mmss(d: Duration) -> String {
    let secs = d.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// The track's title and its artists joined with `, `; empty when missing.
pub fn track_text(track: &Track) -> (String, String) {
    let title = track.title.clone().unwrap_or_default();
    let artist = track.artists.join(", ");
    (title, artist)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mmss_pads_seconds() {
        assert_eq!(mmss(Duration::from_secs(0)), "0:00");
        assert_eq!(mmss(Duration::from_secs(187)), "3:07");
        assert_eq!(mmss(Duration::from_millis(3_660_999)), "61:00");
    }

    #[test]
    fn time_label_with_and_without_length() {
        let pos = Duration::from_secs(65);
        assert_eq!(time_label(pos, None), "1:05");
        assert_eq!(
            time_label(pos, Some(Duration::from_secs(200))),
            "1:05 / 3:20"
        );
    }

    #[test]
    fn track_text_joins_artists() {
        let track = Track {
            title: Some("Song".into()),
            artists: vec!["A".into(), "B".into()],
            ..Track::default()
        };
        assert_eq!(track_text(&track), ("Song".into(), "A, B".into()));
        assert_eq!(
            track_text(&Track::default()),
            (String::new(), String::new())
        );
    }
}
