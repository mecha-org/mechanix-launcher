use std::collections::VecDeque;

use mecha_wayland::prelude::*;

use crate::notification_store::Entry;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Banner {
    #[default]
    Hidden,
    Shown,
}

#[derive(Default)]
pub struct HeadsupQueue {
    entries: VecDeque<Entry>,
    pub banner: Banner,
}

impl Resource for HeadsupQueue {}

impl HeadsupQueue {
    pub fn push(&mut self, entry: Entry) {
        self.entries.push_back(entry);
    }

    pub fn pop(&mut self) -> Option<Entry> {
        self.entries.pop_front()
    }
}
