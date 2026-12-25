use crate::card::Card;
use crate::card_actions::{ActionPressed, CardActions, ToggleActions};
use crate::notify_signal::NotificationSignal::ReplyToNotifications;
use crate::style::space;
use mecha_wayland::mechanix_widgets::{ButtonBuilder, ButtonVariant, FontContextExt, button};
use mecha_wayland::prelude::*;

pub struct ReplyFieldBuilder {
    pub card: NodeId,
    pub bar: Handle<CardActions>,
}

pub struct ReplyField {
    input: Handle<Input>,
    bar: Handle<CardActions>,
}

impl Build for ReplyFieldBuilder {
    type Widget = ReplyField;
}

impl Widget for ReplyField {
    type Builder = ReplyFieldBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = column_style();
        let card = b.card;

        s.on::<ActionPressed>(me, |ctx, _| open(ctx, true));
        s.on::<NavBack>(me, |ctx, _| open(ctx, false));

        let font = s.font(FontWeight::Regular);

        let input = s.spawn_with(
            me,
            input(font).style(LayoutStyle::default().width(percent(100.0))),
            (NavItem(true),),
        );

        let buttons = s.spawn_with(me, div().style(row_style()), (NavGroup::row(),));
        let send = s.spawn_with(buttons, text_button("Send"), (NavItem(true),));
        let cancel = s.spawn_with(buttons, text_button("Cancel"), (NavItem(true),));

        s.on::<InputSubmit>(input, move |ctx, _| send_reply(ctx, card));
        s.on::<Clicked>(send, move |ctx, _| send_reply(ctx, card));
        s.on::<Clicked>(cancel, |ctx, _| open(ctx, false));

        ReplyField { input, bar: b.bar }
    }
}

fn open(ctx: &mut Context<'_, ReplyField>, opened: bool) {
    ctx.set_display(if opened {
        Display::Flex
    } else {
        Display::Hidden
    });
    let input = ctx.me().input;
    ctx.emit(InputFocus { focused: opened }, input);
    let bar = ctx.me().bar;
    ctx.emit(ToggleActions(!opened), bar);
    ctx.signal(FocusItem(if opened { input.id() } else { bar.id() }));
}

fn send_reply(ctx: &mut Context<'_, ReplyField>, card: NodeId) {
    let input = ctx.me().input;
    let Some(field) = ctx.widget::<Input>(input) else {
        return;
    };
    let text = field.text().to_string();
    if text.trim().is_empty() {
        return;
    }
    let Some(id) = ctx.widget::<Card>(card).map(|c| c.notification_id) else {
        return;
    };
    ctx.signal(ReplyToNotifications(id, text));
    open(ctx, false);
}

fn text_button(label: &str) -> ButtonBuilder {
    button().variant(ButtonVariant::Text).label(label)
}

fn column_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .width(percent(100.0))
        .gap(px(space::ACTION_GAP.dp()))
        .display(Display::Hidden)
}

fn row_style() -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .gap(px(space::ACTION_GAP.dp()))
        .align_items(Align::Center)
}
