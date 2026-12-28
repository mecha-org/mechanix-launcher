use crate::notify_signal::NotificationSignal::SnoozeNotifiation;
use crate::snooze_controls::SnoozeControls;
use crate::style::{SHEET, size, space, text};
use mecha_wayland::mechanix_widgets as mw;
use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, SheetClosed, bottom_sheet,
};
use mecha_wayland::prelude::*;

const MENU_ITEMS: [(&str, SnoozeControls); 2] = [
    ("Remind in 15min", SnoozeControls::Mins(15)),
    ("Mute for 1 hr", SnoozeControls::Hours(1)),
];

pub struct ShowOptionsMenu {
    pub notification_id: u32,
    pub app_name: String,
}
impl Event for ShowOptionsMenu {}

pub struct OptionsMenuBuilder;

/// Holds the navigation focus while it shows, and hides on a Back.
pub struct OptionsMenu {
    notification_id: Option<u32>,
}

impl Build for OptionsMenuBuilder {
    type Widget = OptionsMenu;
}

impl Widget for OptionsMenu {
    type Builder = OptionsMenuBuilder;

    fn build(_: OptionsMenuBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .absolute()
            .inset(Insets::all(px(0.0)))
            .hidden();
        s.component_mut::<Viewport>(me).unwrap().clip = true;
        *s.component_mut::<NavGroup>(me).unwrap() = NavGroup::column().modal();

        let sheet = s.spawn(me, bottom_sheet().scrim(true).style(SHEET));
        let body = s
            .widget::<BottomSheet>(sheet)
            .expect("the sheet is built")
            .body();
        *s.component_mut::<LayoutStyle>(body).unwrap() = body_style();
        let list = s.spawn(body, scrollable().style(list_style()));

        for (label, choice) in MENU_ITEMS {
            let row = spawn_row(s, list, label);
            s.clickable(row, move |ctx, _| {
                if let Some(id) = ctx.me().notification_id {
                    ctx.signal(SnoozeNotifiation(id, choice.millis().0));
                }
                ctx.set_display(Display::Hidden);
            });
        }

        s.on::<SheetClosed>(sheet, |ctx, _| {
            ctx.set_display(Display::Hidden);
        });

        s.on::<NavBack>(me, |ctx, _| {
            ctx.set_display(Display::Hidden);
        });

        s.on::<ShowOptionsMenu>(me, move |ctx, e| {
            ctx.me().notification_id = Some(e.notification_id);
            if let Some(mut sheet) = ctx.at(sheet) {
                sheet.set_title(e.app_name.clone());
                sheet.open();
            }
            ctx.set_display(Display::Flex);
        });

        OptionsMenu {
            notification_id: None,
        }
    }
}

fn body_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .shrink(1.0)
        .min_height(px(0.0))
}

// Shrinks to the space the sheet has; what doesn't fit scrolls.
fn list_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .width(percent(100.0))
        .shrink(1.0)
        .min_height(px(0.0))
        .padding(Insets::new(
            px(0.0),
            px(0.0),
            px(space::SHEET_BOTTOM.dp()),
            px(0.0),
        ))
}

fn spawn_row(
    s: &mut Spawner<'_, OptionsMenu>,
    list: Handle<Scrollable>,
    label: &str,
) -> Handle<Div> {
    let row = s.spawn(
        list,
        div().style(
            LayoutStyle::default()
                .row()
                .align_items(Align::Center)
                .width(percent(100.0))
                .height(px(size::SHEET_ROW_HEIGHT))
                .shrink(0.0)
                .padding(Insets::symmetric(px(space::SHEET_X.dp()), px(0.0))),
        ),
    );
    s.spawn(
        row,
        mw::text(label)
            .variant(text::MENU_ITEM.variant)
            .color(text::MENU_ITEM.color)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis),
    );
    row
}
