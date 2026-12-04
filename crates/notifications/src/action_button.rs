use crate::card_actions::CardActions;
use crate::reply_field::ReplyFieldBuilder;
use crate::style::{size, space};
use mecha_wayland::mechanix_widgets as mw;
use mecha_wayland::prelude::*;

pub struct ActionButtonBuilder {
    pub key: String,
    pub label: String,
    pub card: NodeId,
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
        *s.component_mut::<LayoutStyle>(me).unwrap() = style();

        let mut action_button = ActionButton { child: None };

        if b.key == "inline-reply" {
            let reply = ReplyFieldBuilder {
                card: b.card,
                bar: b.bar,
            };
            action_button.child = Some(s.spawn(b.slot, reply).id());
        }

        s.spawn(
            me,
            mw::text(b.label.to_uppercase())
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis),
        );
        action_button
    }
}

fn style() -> LayoutStyle {
    let pad = px(space::ACTION_PAD_X.dp());
    LayoutStyle::default()
        .center()
        .height(px(size::ACTION_CHIP_HEIGHT))
        .shrink(1.0)
        .min_width(px(0.0))
        .padding(Insets::new(px(0.0), pad, px(0.0), pad))
}
