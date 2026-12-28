use crate::action_button::{ChipFill, chip, touch_style};
use crate::card_actions::{ActionPressed, CardActions, ToggleActions};
use crate::notify_signal::NotificationSignal::ReplyToNotifications;
use crate::style::{color, size, space, text};
use mecha_wayland::mechanix_widgets::{self as mw, Button, ButtonContextExt, FontContextExt};
use mecha_wayland::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyState {
    Open,
    Closed,
}

pub struct ReplyToggled(pub ReplyState);
impl Event for ReplyToggled {}

pub struct ReplyFieldBuilder {
    pub notification_id: u32,
    pub body: NodeId,
    pub bar: Handle<CardActions>,
}

pub struct ReplyField {
    body: NodeId,
    input: Handle<Input>,
    hint: Handle<Div>,
    send: Handle<Button>,
    bar: Handle<CardActions>,
}

impl Build for ReplyFieldBuilder {
    type Widget = ReplyField;
}

impl Widget for ReplyField {
    type Builder = ReplyFieldBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = column_style();
        let id = b.notification_id;

        s.on::<ActionPressed>(me, |ctx, _| open(ctx, ReplyState::Open));
        s.on::<NavBack>(me, |ctx, _| open(ctx, ReplyState::Closed));
        s.on::<Clicked>(me, |ctx, _| ctx.stop_propagation());

        let (input, hint) = spawn_field(s, me);

        let buttons = s.spawn_with(me, div().style(row_style()), (NavGroup::row(),));
        let send = s.spawn(buttons, chip(ChipFill::Filled).label("SEND").disabled(true));
        let cancel = s.spawn(buttons, chip(ChipFill::Outlined).label("CANCEL"));
        for button in [send, cancel] {
            *s.component_mut::<LayoutStyle>(button).unwrap() = touch_style();
        }

        s.on::<InputChanged>(input, |ctx, _| sync(ctx));
        s.on::<InputEdit>(input, |ctx, _| sync(ctx));
        s.on::<InputSubmit>(input, move |ctx, _| send_reply(ctx, id));
        s.on::<Clicked>(send, move |ctx, _| send_reply(ctx, id));
        s.on::<Clicked>(cancel, |ctx, _| open(ctx, ReplyState::Closed));

        ReplyField {
            body: b.body,
            input,
            hint,
            send,
            bar: b.bar,
        }
    }
}

fn spawn_field(
    s: &mut Spawner<'_, ReplyField>,
    me: Handle<ReplyField>,
) -> (Handle<Input>, Handle<Div>) {
    let field = s.spawn(me, div().style(field_style()));
    s.component_mut::<Viewport>(field).unwrap().clip = true;

    let font = s.font(FontWeight::Regular);
    let font_size = s.typography(text::REPLY.variant).font_size.round() as u16;
    let input = s.spawn(
        field,
        input(font)
            .size(font_size)
            .color(s.color(text::REPLY.color))
            .caret(s.color(color::REPLY_LINE))
            .border(0.0, Color::TRANSPARENT)
            .style(LayoutStyle::default().width(percent(100.0))),
    );
    *s.component_mut::<LayoutStyle>(input).unwrap() = input_style();

    let hint = s.spawn(input, div().style(hint_style()));
    s.spawn(
        hint,
        mw::text("Reply…")
            .variant(text::REPLY_HINT.variant)
            .color(text::REPLY_HINT.color)
            .max_lines(1),
    );

    s.spawn(
        field,
        div()
            .background(s.color(color::REPLY_LINE))
            .style(LayoutStyle::default().size(percent(100.0), px(size::REPLY_LINE))),
    );
    (input, hint)
}

fn sync(ctx: &mut Context<'_, ReplyField>) {
    let (input, hint, send) = (ctx.me().input, ctx.me().hint, ctx.me().send);
    let Some(field) = ctx.widget::<Input>(input) else {
        return;
    };
    let empty = field.text().is_empty() && field.preedit().is_none_or(str::is_empty);
    let blank = field.text().trim().is_empty();

    if let Some(mut hint) = ctx.at(hint) {
        hint.set_display(if empty {
            Display::Flex
        } else {
            Display::Hidden
        });
    }
    if let Some(mut send) = ctx.at(send) {
        send.set_disabled(blank);
    }
}

fn open(ctx: &mut Context<'_, ReplyField>, state: ReplyState) {
    let body = ctx.me().body;
    ctx.emit(ReplyToggled(state), body);

    let opened = state == ReplyState::Open;
    ctx.set_display(if opened {
        Display::Flex
    } else {
        Display::Hidden
    });
    let input = ctx.me().input;
    if let Some(mut field) = ctx.at(input) {
        field.set_text("");
    }
    sync(ctx);
    ctx.emit(InputFocus { focused: opened }, input);
    let bar = ctx.me().bar;
    ctx.emit(ToggleActions(!opened), bar);
    ctx.signal(FocusItem(if opened { input.id() } else { bar.id() }));
}

fn send_reply(ctx: &mut Context<'_, ReplyField>, id: u32) {
    let input = ctx.me().input;
    let Some(field) = ctx.widget::<Input>(input) else {
        return;
    };
    let text = field.text().to_string();
    if text.trim().is_empty() {
        return;
    }
    ctx.signal(ReplyToNotifications(id, text));
    open(ctx, ReplyState::Closed);
}

fn column_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .width(percent(100.0))
        .gap(px(space::REPLY_TO_ACTIONS.dp()))
        .display(Display::Hidden)
}

fn row_style() -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .gap(px(space::ACTION_GAP.dp()))
        .align_items(Align::Center)
}

fn field_style() -> LayoutStyle {
    LayoutStyle::default().column().width(percent(100.0))
}

fn input_style() -> LayoutStyle {
    LayoutStyle::default()
        .relative()
        .row()
        .align_items(Align::Center)
        .size(percent(100.0), px(size::REPLY_FIELD))
}

fn hint_style() -> LayoutStyle {
    LayoutStyle::default()
        .absolute()
        .inset(Insets::all(px(0.0)))
        .row()
        .align_items(Align::Center)
}
