use crate::actions::{DEFAULT, NotificationActions};
use crate::card_actions::{CardActionsBuilder, ToggleActions};
use crate::card_hints::{CardHintsBuilder, UpdateHints};
use crate::group::{GroupState, GroupToggled};
use crate::hints::Hints;
use crate::markup::Run;
use crate::notification_store::NotificationStore;
use crate::notify_signal::NotificationSignal::InvokeAction;
use crate::ongoing_dbus::interface::{CardPlace, OngoingKind, spawn_view};
use crate::reply_field::{ReplyState, ReplyToggled};
use crate::rich_text::{RichTextBuilder, RichTextExt};
use crate::style::{size, space, text};
use mecha_wayland::mechanix_widgets::prelude::TextContextExt;
use mecha_wayland::mechanix_widgets::{self as mw};
use mecha_wayland::prelude::*;

pub struct CardBodyBuilder {
    pub notification_id: u32,
    pub summary: String,
    pub runs: Vec<Run>,
    pub actions: NotificationActions,
    pub ongoing: Option<OngoingKind>,
    pub place: CardPlace,
    pub hints: Hints,
}

pub struct CardBody {
    notification_id: u32,
    reply: ReplyState,
    expand: CardExpand,
    message: Handle<Div>,
}

impl CardBody {
    /// Around the text, apart from the actions under it: where the
    /// navigation focus is for the notification itself, once its card makes
    /// it a control.
    pub(crate) fn message(&self) -> Handle<Div> {
        self.message
    }

    #[cfg(test)]
    pub(crate) fn is_expanded(&self) -> bool {
        self.expand == CardExpand::Expanded
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardExpand {
    Expanded,
    Collapsed,
}

pub struct ExpandCard(pub CardExpand);
impl Event for ExpandCard {}

pub struct BodyTapped;
impl Event for BodyTapped {}

pub struct UpdateBody {
    pub summary: String,
    pub runs: Vec<Run>,
    pub hints: Hints,
}
impl Event for UpdateBody {}

impl Build for CardBodyBuilder {
    type Widget = CardBody;
}

impl Widget for CardBody {
    type Builder = CardBodyBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = column_style();

        let text = s.spawn(me, div().style(text_style()));
        let message = s.spawn(
            text,
            div().style(
                LayoutStyle::default()
                    .absolute()
                    .inset(Insets::all(px(-size::FOCUS_FRAME))),
            ),
        );
        let hints = s.spawn(text, CardHintsBuilder { hints: b.hints });
        let summary = s.spawn(
            text,
            mw::text(b.summary)
                .variant(text::CARD_TITLE.variant)
                .color(text::CARD_TITLE.color)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis),
        );
        let rich_text = s.spawn(text, RichTextBuilder { runs: b.runs });
        if let Some(kind) = b.ongoing {
            spawn_view(s, me.id(), kind, b.notification_id, b.place);
        }
        let actions = s.spawn(
            me,
            CardActionsBuilder {
                notification_id: b.notification_id,
                slot: me.id(),
                actions: b.actions,
            },
        );

        s.on::<UpdateBody>(me, move |ctx, e| {
            ctx.emit(UpdateHints(e.hints.clone()), hints);
            ctx.at(summary).unwrap().set_text(e.summary.clone());
            // TODO: update the body's runs
            ctx.at(rich_text).unwrap().set_run(e.runs.clone());
        });

        s.on::<GroupToggled>(me, move |ctx, e| {
            let body = match e.0 {
                GroupState::Open => text::CARD_BODY_EXPANDED,
                GroupState::Closed => text::CARD_BODY,
            };
            ctx.at(rich_text).unwrap().set_text_color(body.color);
            if e.0 == GroupState::Closed {
                ctx.emit(ExpandCard(CardExpand::Collapsed), me);
            }
        });

        s.on::<BodyTapped>(me, move |ctx, _| on_tapped(ctx));

        s.on::<ReplyToggled>(me, |ctx, e| ctx.me().reply = e.0);

        s.on::<ExpandCard>(me, move |ctx, e| {
            if ctx.me().reply == ReplyState::Open {
                return;
            }
            ctx.me().expand = e.0;
            let wrap = match e.0 {
                CardExpand::Expanded => TextWrap::Word,
                CardExpand::Collapsed => TextWrap::NoWrap,
            };
            TextContextExt::set_wrap(&mut ctx.at(summary).unwrap(), wrap);
            ctx.at(rich_text).unwrap().set_text_wrap(wrap);
            ctx.emit(ToggleActions(e.0 == CardExpand::Expanded), actions);
        });

        CardBody {
            notification_id: b.notification_id,
            reply: ReplyState::Closed,
            expand: CardExpand::Collapsed,
            message,
        }
    }
}

fn on_tapped(ctx: &mut Context<'_, CardBody>) {
    let me = ctx.handle();
    let id = ctx.me().notification_id;
    if ctx.me().reply == ReplyState::Open {
        return;
    }
    if ctx.me().expand == CardExpand::Collapsed {
        ctx.emit(ExpandCard(CardExpand::Expanded), me);
        return;
    }
    let opens_app = ctx
        .resource::<NotificationStore>()
        .get(id)
        .is_some_and(|entry| entry.notification.actions.has_default());
    if opens_app {
        ctx.signal(InvokeAction(id, DEFAULT.into()));
    } else {
        ctx.emit(ExpandCard(CardExpand::Collapsed), me);
    }
}

fn text_style() -> LayoutStyle {
    LayoutStyle::default()
        .relative()
        .column()
        .gap(px(space::TITLE_TO_BODY.dp()))
        .width(percent(100.0))
        .min_width(px(0.0))
}

fn column_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .gap(px(space::TITLE_TO_BODY.dp()))
        .grow(1.0)
        .shrink(1.0)
        .min_width(px(0.0))
}
