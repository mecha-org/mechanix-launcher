//! The long-press choices row, as geometry: where it opens over the held key
//! and which choice a finger sliding over it picks. Pure; the
//! [`tracker`](super::tracker) owns the open row and the `more_keys` widget
//! draws it.

use std::time::Duration;

use mecha_wayland::prelude::*;

#[cfg(test)]
use crate::widget::popup::GAP;

/// How long a key with choices is held before its row opens (AOSP default).
pub(crate) const LONG_PRESS: Duration = Duration::from_millis(300);

/// An open choices row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChoicesRow {
    pub choices: Vec<String>,
    /// The whole row, in window coordinates.
    pub rect: Rect,
    /// The long-pressed key, in window coordinates.
    pub key: Rect,
    /// The keyboard's bottom edge (of the `bounds` it opened in).
    pub bottom: f32,
    /// One cell's width.
    pub cell_w: f32,
    /// The choice a release would type, if any.
    pub highlighted: Option<usize>,
    /// Whether the choices run right to left from the key, because the row
    /// has no room to the key's right: the first choice stays over the key.
    pub mirrored: bool,
}

impl ChoicesRow {
    /// The row for a key at `key`, inside `bounds` (the keyboard plus the
    /// headroom above it): its bottom `gap` (the pop-up's, at the current
    /// scale) above the key, one key-sized cell
    /// per choice with the first over the key, running right (or left when
    /// there is no room), then pushed inside `bounds` as `popup_rect` does.
    /// Cells shrink only when the row is wider than `bounds`. The first
    /// choice is highlighted.
    ///
    /// Choice `anchor` (past the end: the last) goes over the key instead
    /// of the first, and is highlighted; a row anchored past its first
    /// choice keeps its order (never mirrors): the choices left of the
    /// anchor run left of the key.
    pub(crate) fn open(
        key: Rect,
        bounds: Rect,
        gap: f32,
        choices: Vec<String>,
        anchor: usize,
    ) -> ChoicesRow {
        let anchor = anchor.min(choices.len().saturating_sub(1));
        let n = choices.len().max(1) as f32;
        let cell_w = key.size.width.min(bounds.size.width / n);
        let (w, h) = (cell_w * n, key.size.height);
        let mirrored = anchor == 0 && key.origin.x + w > bounds.right();
        let x = if mirrored {
            key.origin.x + cell_w - w
        } else {
            key.origin.x - cell_w * anchor as f32
        };
        let y = key.origin.y - gap - h;
        let x = x.min(bounds.right() - w).max(bounds.origin.x);
        let y = y.min(bounds.bottom() - h).max(bounds.origin.y);
        ChoicesRow {
            choices,
            rect: Rect::new(x, y, w, h),
            key,
            bottom: bounds.bottom(),
            cell_w,
            highlighted: Some(anchor),
            mirrored,
        }
    }

    /// The finger moved to `p`: the cell under it (clamped to the row's
    /// ends) is highlighted, or none once it is more than half a key height
    /// below the long-pressed key, or below the keyboard for a bottom-row key
    /// (a release there cancels). Resting on the key, or just under it,
    /// keeps a highlight.
    pub(crate) fn track(&mut self, p: Point) {
        let cancel = (self.key.bottom() + self.key.size.height / 2.0).min(self.bottom);
        if p.y > cancel {
            self.highlighted = None;
            return;
        }
        let last = self.choices.len().saturating_sub(1);
        let slot = ((p.x - self.rect.origin.x) / self.cell_w).floor();
        let slot = (slot.max(0.0) as usize).min(last);
        self.highlighted = Some(self.choice_at(slot));
    }

    /// Highlight the cell right or left of the highlighted one, if there is
    /// one; with none, the one over the key.
    pub(crate) fn step(&mut self, right: bool) {
        let last = self.choices.len().saturating_sub(1);
        self.highlighted = Some(match self.highlighted {
            // Cells and choices swap the same way.
            Some(c) => {
                let slot = self.choice_at(c);
                let slot = if right {
                    (slot + 1).min(last)
                } else {
                    slot.saturating_sub(1)
                };
                self.choice_at(slot)
            }
            None => 0,
        });
    }

    /// The choice drawn in cell `slot`, counting cells left to right.
    pub(crate) fn choice_at(&self, slot: usize) -> usize {
        if self.mirrored {
            self.choices.len() - 1 - slot
        } else {
            slot
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 500-wide keyboard under a 70 px headroom strip.
    const BOUNDS: Rect = Rect::new(0.0, 0.0, 500.0, 320.0);

    fn choices(s: &str) -> Vec<String> {
        s.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn opens_above_key_with_first_highlighted() {
        let key = Rect::new(100.0, 200.0, 50.0, 50.0);
        let row = ChoicesRow::open(key, BOUNDS, GAP, choices("3 é è ê ë ē"), 0);
        assert_eq!(row.highlighted, Some(0));
        assert_eq!(row.cell_w, 50.0);
        assert_eq!(row.rect, Rect::new(100.0, 146.0, 300.0, 50.0));
        assert!(!row.mirrored);
    }

    #[test]
    fn edge_key_row_is_pushed_inside_bounds() {
        // `q` at the left edge, top row: the row rises into the headroom.
        let q = Rect::new(0.0, 80.0, 50.0, 50.0);
        let row = ChoicesRow::open(q, BOUNDS, GAP, choices("1"), 0);
        assert_eq!(row.rect, Rect::new(0.0, 26.0, 50.0, 50.0));
        // `p` at the right edge: the choices run left, the first over `p`.
        let p = Rect::new(450.0, 80.0, 50.0, 50.0);
        let row = ChoicesRow::open(p, BOUNDS, GAP, choices("0 a b"), 0);
        assert!(row.mirrored);
        assert_eq!(row.rect, Rect::new(350.0, 26.0, 150.0, 50.0));
        assert_eq!(row.choice_at(2), 0);
        // Too long for either side: pushed inside, cells shrunk to fit.
        let o = Rect::new(400.0, 80.0, 50.0, 50.0);
        let row = ChoicesRow::open(
            o,
            BOUNDS,
            GAP,
            choices("a b c d e f g h i j k l m n o p"),
            0,
        );
        assert!(row.rect.origin.x >= 0.0 && row.rect.right() <= 500.0);
        assert_eq!(row.cell_w, 500.0 / 16.0);
        // Above the headroom: pushed down.
        let high = Rect::new(0.0, 10.0, 50.0, 50.0);
        assert_eq!(
            ChoicesRow::open(high, BOUNDS, GAP, choices("1"), 0)
                .rect
                .origin
                .y,
            0.0
        );
    }

    #[test]
    fn sliding_picks_cell_under_finger_and_clamps_at_ends() {
        let key = Rect::new(100.0, 200.0, 50.0, 50.0);
        let mut row = ChoicesRow::open(key, BOUNDS, GAP, choices("3 é è ê"), 0);
        row.track(Point::new(260.0, 170.0));
        assert_eq!(row.highlighted, Some(3));
        row.track(Point::new(160.0, 220.0));
        assert_eq!(row.highlighted, Some(1));
        row.track(Point::new(20.0, 170.0));
        assert_eq!(row.highlighted, Some(0));
        row.track(Point::new(490.0, 170.0));
        assert_eq!(row.highlighted, Some(3));
        // Mirrored: the cell left of the key is the second choice.
        let p = Rect::new(450.0, 200.0, 50.0, 50.0);
        let mut row = ChoicesRow::open(p, BOUNDS, GAP, choices("0 a b"), 0);
        row.track(Point::new(420.0, 170.0));
        assert_eq!(row.highlighted, Some(1));
    }

    #[test]
    fn stepping_goes_by_the_cells_and_stops_at_the_ends() {
        let key = Rect::new(100.0, 200.0, 50.0, 50.0);
        let mut row = ChoicesRow::open(key, BOUNDS, GAP, choices("3 é è"), 0);
        for (right, now) in [(false, 0), (true, 1), (true, 2), (true, 2), (false, 1)] {
            row.step(right);
            assert_eq!(row.highlighted, Some(now));
        }
        // Mirrored, the first choice is the last cell.
        let p = Rect::new(450.0, 200.0, 50.0, 50.0);
        let mut row = ChoicesRow::open(p, BOUNDS, GAP, choices("0 a b"), 0);
        for (right, now) in [(true, 0), (false, 1), (false, 2), (false, 2), (true, 1)] {
            row.step(right);
            assert_eq!(row.highlighted, Some(now));
        }
    }

    #[test]
    fn anchored_row_puts_its_anchor_over_the_key() {
        let key = Rect::new(200.0, 200.0, 50.0, 50.0);
        let row = ChoicesRow::open(key, BOUNDS, GAP, choices("a b c d e f"), 3);
        assert_eq!(row.highlighted, Some(3));
        assert_eq!(row.rect, Rect::new(50.0, 146.0, 300.0, 50.0));
        assert!(!row.mirrored);
        // Near the right edge: pushed inside, in order, not mirrored.
        let p = Rect::new(450.0, 200.0, 50.0, 50.0);
        let mut row = ChoicesRow::open(p, BOUNDS, GAP, choices("a b c d e f"), 1);
        assert!(!row.mirrored);
        assert_eq!(row.rect.right(), 500.0);
        row.track(Point::new(490.0, 170.0));
        assert_eq!(row.highlighted, Some(5));
        // An anchor past the end is the last choice.
        let row = ChoicesRow::open(key, BOUNDS, GAP, choices("a b"), 7);
        assert_eq!(row.highlighted, Some(1));
    }

    #[test]
    fn sliding_far_below_cancels() {
        let key = Rect::new(100.0, 200.0, 50.0, 50.0);
        let mut row = ChoicesRow::open(key, BOUNDS, GAP, choices("3 é"), 0);
        // Anywhere on the key, at its bottom edge and in the gap just below
        // it, the finger still picks a cell.
        for y in [205.0, 240.0, 250.0, 262.0, 275.0] {
            row.track(Point::new(120.0, y));
            assert_eq!(row.highlighted, Some(0), "y = {y}");
        }
        // Clearly below the key (more than half a key under it): cancel.
        row.track(Point::new(120.0, 276.0));
        assert_eq!(row.highlighted, None);
        row.track(Point::new(120.0, 320.0));
        assert_eq!(row.highlighted, None);
        // Coming back up picks a cell again.
        row.track(Point::new(160.0, 170.0));
        assert_eq!(row.highlighted, Some(1));
    }

    #[test]
    fn bottom_row_key_cancels_below_the_keyboard() {
        // A bottom-row key 8 px above the keyboard's bottom edge (320): half
        // a key under it (325) is past the edge, so the edge is the line.
        let key = Rect::new(100.0, 262.0, 50.0, 50.0);
        let mut row = ChoicesRow::open(key, BOUNDS, GAP, choices("3 é"), 0);
        for y in [270.0, 312.0, 320.0] {
            row.track(Point::new(120.0, y));
            assert_eq!(row.highlighted, Some(0), "y = {y}");
        }
        row.track(Point::new(120.0, 321.0));
        assert_eq!(row.highlighted, None);
    }
}
