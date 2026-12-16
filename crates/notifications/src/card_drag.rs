use crate::style::swipe::{DISMISS, REVEAL_MIN, SLOP};
use mecha_wayland::prelude::{ContactId, Point};

#[derive(Default)]
pub struct CardDrag {
    offset: f32,
    gesture: Gesture,
}

#[derive(Default)]
enum Gesture {
    #[default]
    Idle,
    Pressing(PressState),
    Swiping(PressState),
    Moved,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Axis {
    Horizontal,
    Vertical,
}

fn axis(dx: f32, dy: f32) -> Option<Axis> {
    if dx.abs() <= SLOP && dy.abs() <= SLOP {
        return None;
    }
    if dx.abs() > dy.abs() {
        Some(Axis::Horizontal)
    } else {
        Some(Axis::Vertical)
    }
}

struct PressState {
    contact: ContactId,
    origin: Point,
    card_offset: f32,
}

/// How far the card can be dragged each way.
#[derive(Debug, Clone, Copy)]
pub struct SwipeRange {
    /// Left, until the swipe buttons show fully.
    pub open: f32,
    /// Right, the card's whole width.
    pub card: f32,
}

#[derive(Debug, PartialEq)]
pub enum Moved {
    Ignore,
    Claim,
    Slide(f32),
}

#[derive(Debug, PartialEq)]
pub enum Settle {
    Ignore,
    Rest(f32),
    Dismiss,
}

impl CardDrag {
    pub fn offset(&self) -> f32 {
        self.offset
    }

    pub fn set_offset(&mut self, offset: f32) {
        self.offset = offset;
    }

    pub fn press(&mut self, contact: ContactId, pos: Point) {
        if matches!(self.gesture, Gesture::Pressing(_) | Gesture::Swiping(_)) {
            return;
        }
        self.gesture = Gesture::Pressing(PressState {
            contact,
            origin: pos,
            card_offset: self.offset,
        });
    }

    pub fn update(&mut self, contact: ContactId, pos: Point, range: SwipeRange) -> Moved {
        match &self.gesture {
            Gesture::Pressing(p) if p.contact == contact => {
                let (dx, dy) = (pos.x - p.origin.x, pos.y - p.origin.y);
                match axis(dx, dy) {
                    Some(Axis::Horizontal) => Moved::Claim,
                    Some(Axis::Vertical) => {
                        self.gesture = Gesture::Moved;
                        Moved::Ignore
                    }
                    None => Moved::Ignore,
                }
            }
            Gesture::Swiping(p) if p.contact == contact => {
                let dx = pos.x - p.origin.x;
                self.offset = (p.card_offset + dx).clamp(-range.open, range.card);
                Moved::Slide(self.offset)
            }
            _ => Moved::Ignore,
        }
    }

    pub fn start_swipe(&mut self) {
        self.gesture = match std::mem::take(&mut self.gesture) {
            Gesture::Pressing(p) => Gesture::Swiping(p),
            other => other,
        };
    }

    pub fn release(&mut self, contact: ContactId, range: SwipeRange) -> Settle {
        match &self.gesture {
            Gesture::Pressing(p) if p.contact == contact => {
                self.gesture = Gesture::Idle;
                Settle::Ignore
            }
            Gesture::Swiping(p) if p.contact == contact => {
                self.gesture = Gesture::Moved;
                self.settle(range)
            }
            _ => Settle::Ignore,
        }
    }

    fn settle(&mut self, range: SwipeRange) -> Settle {
        if self.offset > 0.0 && self.offset >= range.card * DISMISS {
            return Settle::Dismiss;
        }
        let opened = self.offset < 0.0 && -self.offset >= range.open * REVEAL_MIN;
        self.offset = if opened { -range.open } else { 0.0 };
        Settle::Rest(self.offset)
    }

    pub fn cancel(&mut self) -> f32 {
        if let Gesture::Pressing(p) | Gesture::Swiping(p) = &self.gesture {
            self.offset = p.card_offset;
        }
        self.gesture = Gesture::Idle;
        self.offset
    }

    pub fn was_dragged(&self) -> bool {
        matches!(self.gesture, Gesture::Moved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FINGER: ContactId = ContactId::Touch(0);
    const RANGE: SwipeRange = SwipeRange {
        open: 100.0,
        card: 500.0,
    };

    fn pressed() -> CardDrag {
        let mut drag = CardDrag::default();
        drag.press(FINGER, Point::new(100.0, 100.0));
        drag
    }

    fn moved(drag: &mut CardDrag, dx: f32, dy: f32) -> Moved {
        drag.update(FINGER, Point::new(100.0 + dx, 100.0 + dy), RANGE)
    }

    #[test]
    fn the_axis_is_the_larger_move_past_the_slop() {
        assert_eq!(axis(SLOP, -SLOP), None);
        assert_eq!(axis(-30.0, 10.0), Some(Axis::Horizontal));
        assert_eq!(axis(30.0, -10.0), Some(Axis::Horizontal));
        assert_eq!(axis(10.0, 30.0), Some(Axis::Vertical));
        assert_eq!(axis(-10.0, -30.0), Some(Axis::Vertical));
    }

    #[test]
    fn a_horizontal_move_claims() {
        let mut drag = pressed();
        assert_eq!(moved(&mut drag, -5.0, 0.0), Moved::Ignore, "inside slop");
        assert_eq!(moved(&mut drag, -30.0, 5.0), Moved::Claim);
    }

    #[test]
    fn a_vertical_move_is_left_to_the_list_for_the_whole_press() {
        let mut drag = pressed();
        assert_eq!(moved(&mut drag, 5.0, 30.0), Moved::Ignore);
        assert_eq!(moved(&mut drag, 200.0, 30.0), Moved::Ignore);
        assert_eq!(drag.offset(), 0.0);
        assert_eq!(drag.release(FINGER, RANGE), Settle::Ignore);
        assert!(drag.was_dragged(), "not a tap");
    }

    #[test]
    fn a_horizontal_swipe_slides_with_the_finger_and_stays_horizontal() {
        let mut drag = pressed();
        assert_eq!(moved(&mut drag, -30.0, 0.0), Moved::Claim);
        drag.start_swipe();
        assert_eq!(moved(&mut drag, -60.0, 0.0), Moved::Slide(-60.0));
        assert_eq!(
            moved(&mut drag, -60.0, 200.0),
            Moved::Slide(-60.0),
            "drifting down keeps it a horizontal swipe"
        );
    }

    #[test]
    fn releasing_a_left_swipe_past_reveal_opens_the_card() {
        let mut drag = pressed();
        drag.start_swipe();
        moved(&mut drag, -RANGE.open * REVEAL_MIN - 1.0, 0.0);
        assert_eq!(drag.release(FINGER, RANGE), Settle::Rest(-RANGE.open));
        assert!(drag.was_dragged());
    }

    #[test]
    fn a_left_swipe_stops_at_the_buttons() {
        let mut drag = pressed();
        drag.start_swipe();
        assert_eq!(moved(&mut drag, -300.0, 0.0), Moved::Slide(-RANGE.open));
    }

    #[test]
    fn releasing_a_short_left_swipe_closes_the_card() {
        let mut drag = pressed();
        drag.start_swipe();
        moved(&mut drag, -RANGE.open * REVEAL_MIN + 1.0, 0.0);
        let settled = drag.release(FINGER, RANGE);
        assert_eq!(settled, Settle::Rest(0.0));
    }

    #[test]
    fn releasing_a_right_swipe_past_dismiss_dismisses() {
        let mut drag = pressed();
        drag.start_swipe();
        moved(&mut drag, RANGE.card * DISMISS + 1.0, 0.0);
        assert_eq!(drag.release(FINGER, RANGE), Settle::Dismiss);
    }

    #[test]
    fn a_press_released_without_moving_is_a_tap() {
        let mut drag = pressed();
        assert_eq!(drag.release(FINGER, RANGE), Settle::Ignore);
        assert!(!drag.was_dragged());
    }
}
