use mecha_wayland::prelude::*;

use apps::{DesktopApp, RowIcon};

use crate::items::HomeItem;
use crate::items::content::ItemContent;

const TILE_COLOR: ColorRole = ColorRole::SurfaceContainerHigh;
const ICON: f32 = 72.0; // icons are fixed size, we cannot use Taffy Val

pub struct AppIcon {
    pub entry: DesktopApp,
    // TODO: we don't need this field, the icon can be got from the desktop app right ?
    pub icon: RowIcon,
}

/// As wide as the root allows, never taller than it, always 1:1.
fn tile_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .center()
        .width(percent(100.0))
        .max_height(percent(100.0))
        .aspect_ratio(1.0)
        .shrink(0.0)
}

impl ItemContent for AppIcon {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        let root = s.spawn(parent, div().style(LayoutStyle::default().center()));
        *s.component_mut::<Paint>(root).unwrap() = Paint::None;

        let tile = s.spawn(root, div().style(tile_style()));
        *s.component_mut::<Paint>(tile).unwrap() = Paint::Quad(Quad::new(s.color(TILE_COLOR)));

        self.icon.spawn(s, tile, ICON);

        let entry = self.entry.clone();
        let icon = self.icon;
        s.on::<Clicked>(tile, move |ctx, _| {
            // we clone the clone because we will click this multiple times
            ctx.signal(OpenApp {
                entry: entry.clone(),
                icon,
            })
        });
        root
    }
}

// we need this signal because opening apps requires &mut app. This is the same
// thing that app drawer does
pub struct OpenApp {
    pub entry: DesktopApp,
    pub icon: RowIcon,
}
impl Signal for OpenApp {}
