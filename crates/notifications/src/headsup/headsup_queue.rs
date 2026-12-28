use std::cmp::Reverse;
use std::collections::BinaryHeap;

use mecha_wayland::prelude::*;

use crate::hints::Urgency;

/// Use priority queue to store the notifications with the highest
/// urgency level, if there is a tie then sort them based on the oldest
/// notification id (notifications id's are monotonic)
#[derive(Default)]
pub struct HeadsupQueue {
    waiting: BinaryHeap<(Urgency, Reverse<u32>)>,
}

impl Resource for HeadsupQueue {}

impl HeadsupQueue {
    pub fn push(&mut self, urgency: Urgency, id: u32) {
        self.waiting.push((urgency, Reverse(id)));
    }

    pub fn pop(&mut self) -> Option<u32> {
        let (_, Reverse(id)) = self.waiting.pop()?;
        Some(id)
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn clear(&mut self) {
        self.waiting.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urgent_banners_come_first_and_equal_ones_in_arrival_order() {
        let mut queue = HeadsupQueue::default();
        queue.push(Urgency::LOW, 1);
        queue.push(Urgency::NORMAL, 2);
        queue.push(Urgency::NORMAL, 3);
        queue.push(Urgency::CRITICAL, 4);
        queue.push(Urgency::CRITICAL, 5);

        let order: Vec<u32> = std::iter::from_fn(|| queue.pop()).collect();
        assert_eq!(order, [4, 5, 2, 3, 1]);
    }
}
