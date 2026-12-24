//! The swipes behind each action: the touch counterpart of the
//! `org.mechanix.shortcuts` settings, all in one place.
//!
//! A swipe drives its screen directly, so that it can follow the finger,
//! and ends where the matching `ShellAction` does.

use nav::core::{BOTTOM_EDGE, Direction, Span, Swipe, TOP_EDGE, Timing, swipe};

use crate::{HOME, PANEL};

/// Home: a quick swipe up from the middle of the bottom edge; the corners
/// are the keyboard's. It closes whatever covers home, too.
pub fn home() -> Swipe {
    swipe(BOTTOM_EDGE, Direction::Up, Timing::Quick).span(Span::Middle)
}

/// Recent apps: the same swipe, held.
pub fn recents() -> Swipe {
    swipe(BOTTOM_EDGE, Direction::Up, Timing::Held).span(Span::Middle)
}

/// The keyboard: any swipe up from a bottom corner, quick or held.
pub fn keyboard() -> [Swipe; 2] {
    [Span::LeftCorner, Span::RightCorner]
        .map(|corner| swipe(BOTTOM_EDGE, Direction::Up, Timing::Any).span(corner))
}

/// The app drawer: up, on home; and down to close it.
pub fn drawer() -> Swipe {
    swipe(HOME, Direction::Up, Timing::Any)
}

pub fn drawer_close() -> Swipe {
    swipe(HOME, Direction::Down, Timing::Any)
}

/// The control center: down from the top edge; and up on it to close it.
pub fn panel() -> Swipe {
    swipe(TOP_EDGE, Direction::Down, Timing::Any)
}

pub fn panel_close() -> Swipe {
    swipe(PANEL, Direction::Up, Timing::Any)
}

/// Which half of the top edge [`panel`] starts from says what it shows.
pub fn notifications() -> Swipe {
    panel().span(Span::LeftHalf)
}

pub fn quick_settings() -> Swipe {
    panel().span(Span::RightHalf)
}
