use crate::osd::OsdBuilder;
use mecha_wayland::prelude::*;
use screen::Screen;
pub mod module;
pub mod osd;

pub struct OsdScreen;

impl Screen for OsdScreen {
    fn build(&self, app: &mut App, parent: NodeId) -> NodeId {
        app.spawn(parent, OsdBuilder).id()
    }
}
