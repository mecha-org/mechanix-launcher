use crate::items::HomeItem;
use mecha_wayland::prelude::*;

pub(crate) trait HomeItemContext {
    fn can_drag_at(&mut self, point: Point) -> bool;
    fn set_live_frame(&mut self, insets: Insets<Val>);
    fn clear_live_frame(&mut self);
}

impl HomeItemContext for Context<'_, HomeItem> {
    /// Check whether a window-local point lies inside the content, excluding
    /// the surrounding space reserved for editing controls. Right and bottom
    /// edges are exclusive, so zero-sized content cannot match.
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
