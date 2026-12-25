use mecha_wayland::prelude::*;

use super::{Headsup, HeadsupHidden};
use crate::dbus_spec::NOTIFIFICATION_DISMISSED;
use crate::notify_signal::NotificationSignal::RemoveNotification;
use crate::ongoing_dbus::interface::OngoingKind;
use crate::style::{size, text};

pub struct CloseButtonBuilder {
    pub notification_id: u32,
    pub ongoing: Option<OngoingKind>,
    pub headsup: Handle<Headsup>,
}

pub struct CloseButton;

impl Build for CloseButtonBuilder {
    type Widget = CloseButton;
}

impl Widget for CloseButton {
    type Builder = CloseButtonBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        if let Some(mut style) = s.component_mut::<LayoutStyle>(me) {
            *style = touch_style();
        }
        spawn_glyph(s, me);

        s.on::<Clicked>(me, move |ctx, _| {
            if b.ongoing.is_none() {
                ctx.signal(RemoveNotification(
                    b.notification_id,
                    NOTIFIFICATION_DISMISSED,
                ));
            }
            ctx.emit(HeadsupHidden, b.headsup);
        });
        CloseButton
    }
}

fn spawn_glyph(s: &mut Spawner<'_, CloseButton>, me: Handle<CloseButton>) {
    let glyph = s
        .resource_mut::<Atlas>()
        .insert_svg(assets::icons::CLEAR, size::BANNER_CLOSE as u32);
    let Ok(glyph) = glyph else {
        eprintln!("notifications: could not load the banner's close icon");
        return;
    };
    let color = s.color(text::CARD_TIME.color);
    s.spawn(me, icon(glyph).color(color));
}

fn touch_style() -> LayoutStyle {
    let spill = px((size::BANNER_CLOSE - size::ACTION_TOUCH) / 2.0);
    LayoutStyle::default()
        .center()
        .align_self(Align::Center)
        .size(px(size::ACTION_TOUCH), px(size::ACTION_TOUCH))
        .shrink(0.0)
        .margin(Insets::new(spill, spill, spill, spill))
}
