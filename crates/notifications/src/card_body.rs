use crate::actions::NotificationActions;
use crate::card_actions::{CardActionsBuilder, ToggleActions};
use crate::group::{GroupState, GroupToggled};
use crate::markup::Run;
use crate::reply_field::{ReplyState, ReplyToggled};
use crate::rich_text::{RichTextBuilder, RichTextExt};
use crate::style::{space, text};
use mecha_wayland::mechanix_widgets::prelude::TextContextExt;
use mecha_wayland::mechanix_widgets::{self as mw};
use mecha_wayland::prelude::*;

pub struct CardBodyBuilder {
    pub notification_id: u32,
    pub summary: String,
    pub runs: Vec<Run>,
    pub actions: NotificationActions,
}

pub struct CardBody {
    reply: ReplyState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardExpand {
    Expanded,
    Collapsed,
}

pub struct ExpandCard(pub CardExpand);
impl Event for ExpandCard {}

pub struct UpdateBody {
    pub summary: String,
    pub runs: Vec<Run>,
}
impl Event for UpdateBody {}

impl Build for CardBodyBuilder {
    type Widget = CardBody;
}

impl Widget for CardBody {
    type Builder = CardBodyBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = column_style();

        let summary = s.spawn(
            me,
            mw::text(b.summary)
                .variant(text::CARD_TITLE.variant)
                .color(text::CARD_TITLE.color)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis),
        );
        let rich_text = s.spawn(me, RichTextBuilder { runs: b.runs });
        let actions = s.spawn(
            me,
            CardActionsBuilder {
                notification_id: b.notification_id,
                slot: me.id(),
                actions: b.actions,
            },
        );

        s.on::<UpdateBody>(me, move |ctx, e| {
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
        });

        s.on::<ReplyToggled>(me, |ctx, e| ctx.me().reply = e.0);

        s.on::<ExpandCard>(me, move |ctx, e| {
            if ctx.me().reply == ReplyState::Open {
                return;
            }
            let wrap = match e.0 {
                CardExpand::Expanded => TextWrap::Word,
                CardExpand::Collapsed => TextWrap::NoWrap,
            };
            TextContextExt::set_wrap(&mut ctx.at(summary).unwrap(), wrap);
            ctx.at(rich_text).unwrap().set_text_wrap(wrap);
            ctx.emit(ToggleActions(e.0 == CardExpand::Expanded), actions);
        });

        CardBody {
            reply: ReplyState::Closed,
        }
    }
}

fn column_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .gap(px(space::TITLE_TO_BODY.dp()))
        .grow(1.0)
        .shrink(1.0)
        .min_width(px(0.0))
}
