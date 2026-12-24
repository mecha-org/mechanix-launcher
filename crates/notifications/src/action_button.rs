use crate::actions::INLINE_REPLY;
use crate::card_actions::{ActionPressed, CardActions};
use crate::notify_signal::NotificationSignal::InvokeAction;
use crate::reply_field::ReplyFieldBuilder;
use crate::style::{color, shape, size, space, text};
use mecha_wayland::mechanix_widgets::{self as mw, ButtonBuilder, ButtonVariant, button};
use mecha_wayland::prelude::*;

pub enum ActionsPropagation {
    Internal {
        notification_id: u32,
        slot: NodeId,
        bar: Handle<CardActions>,
    },
    External(NodeId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipFill {
    Filled,
    Outlined,
}

pub struct ActionButtonBuilder {
    pub key: String,
    pub label: String,
    pub fill: ChipFill,
    pub propagation: ActionsPropagation,
}

pub struct ActionButton;

impl Build for ActionButtonBuilder {
    type Widget = ActionButton;
}

impl Widget for ActionButton {
    type Builder = ActionButtonBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        if let Some(mut style) = s.component_mut::<LayoutStyle>(me) {
            *style = touch_style();
        }
        spawn_chip(s, me.id(), &b.label, b.fill);

        // TODO: Refactor internal action propagation handling.
        match b.propagation {
            ActionsPropagation::Internal {
                notification_id,
                slot,
                bar,
            } if b.key == INLINE_REPLY => {
                let reply = ReplyFieldBuilder {
                    notification_id,
                    body: slot,
                    bar,
                };
                let field = s.spawn(slot, reply).id();
                send_key_to(s, me, field, b.key);
            }
            ActionsPropagation::Internal {
                notification_id, ..
            } => invoke_key(s, me, notification_id, b.key),
            ActionsPropagation::External(target) => send_key_to(s, me, target, b.key),
        }
        ActionButton
    }
}

fn invoke_key(
    s: &mut Spawner<'_, ActionButton>,
    me: Handle<ActionButton>,
    notification_id: u32,
    key: String,
) {
    s.on::<Clicked>(me, move |ctx, _| {
        ctx.signal(InvokeAction(notification_id, key.clone()));
    });
}

fn send_key_to(
    s: &mut Spawner<'_, ActionButton>,
    me: Handle<ActionButton>,
    target: NodeId,
    key: String,
) {
    s.on::<Clicked>(me, move |ctx, _| {
        ctx.emit(ActionPressed(key.clone()), target);
    });
}

fn spawn_chip(s: &mut Spawner<'_, ActionButton>, parent: NodeId, label: &str, fill: ChipFill) {
    let button = s.spawn(parent, chip(fill));
    if let Some(mut style) = s.component_mut::<LayoutStyle>(button) {
        *style = shrinking();
    }
    let Some(face) = s.widget::<mw::Button>(button).map(|b| b.native()) else {
        return;
    };
    let style = match fill {
        ChipFill::Filled => text::ACTION_FILLED,
        ChipFill::Outlined => text::ACTION,
    };
    s.spawn(
        face,
        mw::text(label.to_uppercase())
            .variant(style.variant)
            .color(style.color)
            .style(shrinking())
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis),
    );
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
