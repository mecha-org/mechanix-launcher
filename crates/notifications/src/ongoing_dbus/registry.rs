use std::collections::HashMap;

use mecha_wayland::dbus::ExportId;
use mecha_wayland::prelude::*;

use super::interface::OngoingObject;

pub struct OngoingEntry {
    pub export: ExportId,
    pub object: Box<dyn OngoingObject>,
}

#[derive(Default)]
pub struct Registry(pub HashMap<u32, OngoingEntry>);
impl Resource for Registry {}

impl Registry {
    pub fn find(&self, export: ExportId) -> Option<u32> {
        let (id, _) = self.0.iter().find(|(_, entry)| entry.export == export)?;
        Some(*id)
    }
}
