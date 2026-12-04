//! Methods the page calls on a spawned [`HomeItem`]'s context: press
//! hit-testing and the live resize preview. HomeItem keeps its internals
//! here — the page commands, the item applies.

use crate::items::HomeItem;
use mecha_wayland::prelude::*;

/// Extension methods on [`Context`] for driving a spawned [`HomeItem`].
pub(crate) trait HomeItemContext {
    /// Check whether a window-local point lies inside the content,
    /// excluding the surrounding space reserved for editing controls.
    /// Right and bottom edges are exclusive, so zero-sized content
    /// cannot match.
    fn can_drag_at(&mut self, point: Point) -> bool;

    /// Preview the resize frame at `insets`, wrapper-local: the page
    /// computed them from the finger's boundary. Writing only the inset
    /// keeps the rest of the style (absolute position, display) as built,
    /// and the frame carries its strips and beads with it.
    fn set_live_frame(&mut self, insets: Insets<Val>);

    /// Restore the frame to the committed footprint: it fills the
    /// wrapper again.
    fn clear_live_frame(&mut self);
}

impl HomeItemContext for Context<'_, HomeItem> {
    fn can_drag_at(&mut self, point: Point) -> bool {
        let content = self.me().content;
        let rect = self
            .at(content)
            .unwrap()
            .component::<ComputedLayout>()
            .unwrap()
            .rect;

        rect.x() <= point.x
            && point.x < rect.x() + rect.width()
            && rect.y() <= point.y
            && point.y < rect.y() + rect.height()
    }

    fn set_live_frame(&mut self, insets: Insets<Val>) {
        let frame = self.me().resize_frame;
        self.at(frame)
            .unwrap()
            .component_mut::<LayoutStyle>()
            .unwrap()
            .inset = insets;
    }

    fn clear_live_frame(&mut self) {
        self.set_live_frame(Insets::all(px(0.0)))
    }
}
