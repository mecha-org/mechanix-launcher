use crate::card_actions::CardActions;
use crate::reply_field::ReplyFieldBuilder;
use crate::style::{color, shape, size, space, text};
use mecha_wayland::mechanix_widgets::{self as mw, ButtonBuilder, ButtonVariant, button};
use mecha_wayland::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipFill {
    Filled,
    Outlined,
}

pub struct ActionButtonBuilder {
    pub key: String,
    pub label: String,
    pub fill: ChipFill,
    pub notification_id: u32,
    pub slot: NodeId,
    pub bar: Handle<CardActions>,
}

#[derive(Default)]
pub struct ActionButton {
    pub child: Option<NodeId>,
}

impl Build for ActionButtonBuilder {
    type Widget = ActionButton;
}

impl Widget for ActionButton {
    type Builder = ActionButtonBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = touch_style();

        let mut action_button = ActionButton { child: None };

        if b.key == "inline-reply" {
            let reply = ReplyFieldBuilder {
                notification_id: b.notification_id,
                body: b.slot,
                bar: b.bar,
            };
            action_button.child = Some(s.spawn(b.slot, reply).id());
        }

        let button = s.spawn(me, chip(b.fill));
        *s.component_mut::<LayoutStyle>(button).unwrap() = shrinking();
        let face = s.widget::<mw::Button>(button).unwrap().native();
        let label = match b.fill {
            ChipFill::Filled => text::ACTION_FILLED,
            ChipFill::Outlined => text::ACTION,
        };
        s.spawn(
            face,
            mw::text(b.label.to_uppercase())
                .variant(label.variant)
                .color(label.color)
                .style(shrinking())
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis),
        );
        action_button
    }
}

pub(crate) fn chip(fill: ChipFill) -> ButtonBuilder {
    let chip = button().shape(shape::ACTION).style(chip_style());
    match fill {
        ChipFill::Filled => chip
            .variant(ButtonVariant::Filled)
            .background(color::ACTION_FILL)
            .text_color(text::ACTION_FILLED.color),
        ChipFill::Outlined => chip
            .variant(ButtonVariant::Outlined)
            .border_color(color::ACTION_BORDER)
            .text_color(text::ACTION.color),
    }
}

pub(crate) fn touch_style() -> LayoutStyle {
    shrinking().center().height(px(size::ACTION_TOUCH))
}

fn chip_style() -> LayoutStyle {
    LayoutStyle::default()
        .center()
        .height(px(size::ACTION_CHIP_HEIGHT))
        .padding(Insets::symmetric(px(space::ACTION_PAD_X.dp()), px(0.0)))
}

fn shrinking() -> LayoutStyle {
    LayoutStyle::default().shrink(1.0).min_width(px(0.0))
}
