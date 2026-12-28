use std::collections::VecDeque;

use mecha_wayland::prelude::*;

use crate::notification_store::Entry;

#[derive(Default)]
pub struct HeadsupQueue {
    entries: VecDeque<Entry>,
}

impl Resource for HeadsupQueue {}

impl HeadsupQueue {
    pub fn push(&mut self, entry: Entry) {
        self.entries.push_back(entry);
    }

    pub fn pop(&mut self) -> Option<Entry> {
        self.entries.pop_front()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}
