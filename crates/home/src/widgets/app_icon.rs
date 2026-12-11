use mecha_wayland::mechanix_widgets::prelude::{TextVariant, text};
use mecha_wayland::prelude::*;

use apps::{DesktopApp, RowIcon};

use crate::items::HomeItem;
use crate::items::content::ItemContent;

const ICON: f32 = 72.0; // icons are fixed size, we cannot use Taffy Val

pub struct AppIcon {
    pub entry: DesktopApp,
    // TODO: we don't need this field, the icon can be got from the desktop app right ?
    pub icon: RowIcon,
}

impl ItemContent for AppIcon {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        let tile = s.spawn(
            parent,
            div().style(
                LayoutStyle::default()
                    .column()
                    .fill()
                    .aspect_ratio(1.0)
                    .align_items(Align::Center)
                    .justify(Justify::Center),
            ),
        );

        self.icon.spawn(s, tile, ICON);

        // s.spawn(
        //     tile,
        //     text(self.entry.name.clone())
        //         .variant(TextVariant::LabelMedium)
        //         .color(ColorRole::OnSurface)
        //         .max_lines(1),
        // );

        let entry = self.entry.clone();
        let icon = self.icon;
        s.on::<Clicked>(tile, move |ctx, _| {
            // we clone the clone because we will click this multiple times
            ctx.signal(OpenApp {
                entry: entry.clone(),
                icon,
            })
        });
        tile
    }
}

// we need this signal because opening apps requires &mut app. This is the same
// thing that app drawer does
pub struct OpenApp {
    pub entry: DesktopApp,
    pub icon: RowIcon,
}
impl Signal for OpenApp {}
