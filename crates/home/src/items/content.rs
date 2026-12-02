//! Contains content related code
use mecha_wayland::prelude::*;

use crate::items::HomeItem;

// An imitation of impl Screen, except we don't need &mut App to do it, and
// we're limited to a Handle<Div> instead of any node.
pub(crate) trait ItemContent {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div>;
}
