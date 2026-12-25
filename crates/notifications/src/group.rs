use crate::card_body::{BodyTapped, CardBody, CardExpand, ExpandCard};
use crate::count_badge::{CountBadge, SetCount};
use crate::notify_signal::NotificationSignal::CloseGroupNotifications;
use crate::{
    card::{Card, CardBuilder, ToggleCard},
    notification_store::Entry,
};
use mecha_wayland::mechanix_widgets::{self as mw, button};
use mecha_wayland::prelude::*;

use crate::style::{color, shape, size, space, text};

const CARET_UP: &[u8] = include_bytes!("../assets/caret-up.svg");

pub struct ToggleGroup;
impl Event for ToggleGroup {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupState {
    Open,
    Closed,
}

pub struct GroupToggled(pub GroupState);
impl Event for GroupToggled {}

pub struct CardTapped {
    pub body: Handle<CardBody>,
}
impl Event for CardTapped {}

pub struct AddCard(pub Entry);
impl Event for AddCard {}

pub struct RemoveCard(pub NodeId);
impl Event for RemoveCard {}

pub struct CardGroupBuilder {
    pub app_name: String,
    pub entry: Entry,
}

pub struct CardGroup {
    pub app_name: String,
    pub cards: Handle<Div>,
    pub expanded: bool,
}

impl CardGroup {
    /// Whether its cards lie under the newest, `cards` of them in all.
    fn is_stack(&self, cards: usize) -> bool {
        !self.expanded && cards > 1
    }
}

impl Build for CardGroupBuilder {
    type Widget = CardGroup;
}

impl Widget for CardGroup {
    type Builder = CardGroupBuilder;

    fn build(b: CardGroupBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() =
            LayoutStyle::default().column().width(percent(100.0));

        let header = s.spawn_with(
            me,
            div().style(header_style()),
            // Never in on the button that clears the group.
            (NavGroup::row().entry(NavEntry::First),),
        );
        // An item apart from the button beside it: activating it closes the
        // group, as a tap anywhere else on the header does.
        let title = s.spawn(header, div().style(title_style()));
        s.spawn(
            title,
            mw::text(b.app_name.clone())
                .variant(text::GROUP_HEADER.variant)
                .color(text::GROUP_HEADER.color)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis)
                .style(
                    LayoutStyle::default()
                        .grow(1.0)
                        .shrink(1.0)
                        .min_width(px(0.0)),
                ),
        );
        let clear_btn = s.spawn(
            header,
            button()
                .variant(mw::ButtonVariant::Text)
                .text_color(text::GROUP_CLEAR.color)
                .shape(shape::ACTION)
                .style(clear_style())
                .label("CLEAR"),
        );
        *s.component_mut::<LayoutStyle>(clear_btn).unwrap() = LayoutStyle::default().shrink(0.0);

        let up = s
            .resource_mut::<Atlas>()
            .insert_svg(CARET_UP, size::CHEVRON as u32)
            .expect("embedded caret-up glyph is a valid SVG");
        let chevron = s.spawn(header, div().style(chevron_style()));
        s.spawn(chevron, icon(up).color(s.color(text::GROUP_CLEAR.color)));

        let cards = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .column_reverse()
                    .width(percent(100.0)),
            ),
        );
        s.spawn(cards, CardBuilder { entry: b.entry });

        s.on::<ToggleGroup>(me, move |ctx, _| toggle_group(ctx, header));

        s.on::<AddCard>(me, |ctx, e| add_card(ctx, e.0.clone()));
        s.on::<RemoveCard>(me, |ctx, e| remove_card(ctx, e.0));

        s.on::<CardTapped>(cards, move |ctx, e| {
            let count = ctx.tree().children(cards).map_or(0, <[NodeId]>::len);
            if ctx.me().is_stack(count) {
                ctx.emit(ToggleGroup, me);
                return;
            }
            ctx.emit(BodyTapped, e.body);
        });

        let app_name = b.app_name.clone();
        s.on::<Clicked>(header, move |ctx, _| ctx.emit(ToggleGroup, me));
        s.clickable(title, move |ctx, _| ctx.emit(ToggleGroup, me));
        s.on::<Clicked>(clear_btn, move |ctx, _| {
            ctx.signal(CloseGroupNotifications(app_name.clone()))
        });

        CardGroup {
            app_name: b.app_name,
            cards,
            expanded: false,
        }
    }
}

fn add_card(ctx: &mut Context<'_, CardGroup>, entry: Entry) {
    let (cards, expanded) = (ctx.me().cards, ctx.me().expanded);
    let previous = ctx.tree().children(cards).and_then(|c| c.last().copied());
    if let (false, Some(previous)) = (expanded, previous) {
        ctx.emit(ToggleCard, previous);
    }
    let card = ctx.spawn(cards, CardBuilder { entry });

    if let Some(badge) = previous.and_then(|p| badge_of(ctx, p)) {
        ctx.emit(SetCount(1), badge);
    }
    if expanded {
        ctx.emit(GroupToggled(GroupState::Open), card);
    } else {
        let count = ctx.tree().children(cards).map_or(0, <[NodeId]>::len);
        if let Some(badge) = badge_of(ctx, card.id()) {
            ctx.emit(SetCount(count), badge);
        }
    }
}

fn toggle_group(ctx: &mut Context<'_, CardGroup>, header: Handle<Div>) {
    let cards = ctx.me().cards;
    let all = ctx
        .tree()
        .children(cards)
        .map(<[NodeId]>::to_vec)
        .unwrap_or_default();
    let Some((&newest, older)) = all.split_last() else {
        return;
    };
    for &card in older {
        ctx.emit(ToggleCard, card);
    }

    let expanded = !ctx.me().expanded;
    ctx.me().expanded = expanded;

    let state = if expanded {
        GroupState::Open
    } else {
        GroupState::Closed
    };
    ctx.emit(GroupToggled(state), all.clone());
    if expanded {
        ctx.emit(ExpandCard(CardExpand::Expanded), newest);
    }

    let background = if expanded {
        Paint::Quad(Quad::new(ctx.color(color::STACK_EXPANDED)))
    } else {
        Paint::None
    };
    ctx.set_paint(background);

    if let Some(mut header) = ctx.at(header) {
        header.set_display(if expanded {
            Display::Flex
        } else {
            Display::Hidden
        });
    }
    let count = if expanded { 1 } else { all.len() };
    if let Some(badge) = badge_of(ctx, newest) {
        ctx.emit(SetCount(count), badge);
    }
}

fn remove_card(ctx: &mut Context<'_, CardGroup>, card: NodeId) {
    let (cards, expanded) = (ctx.me().cards, ctx.me().expanded);
    let was_shown = !expanded && newest_card(ctx, cards) == Some(card);

    ctx.remove(card);

    let count = card_count(ctx, cards);
    let group = ctx.handle();

    if count == 0 {
        ctx.remove(group);
        return;
    }

    if expanded {
        if count == 1 {
            ctx.emit(ToggleGroup, group);
        }
        return;
    }

    let Some(newest) = newest_card(ctx, cards) else {
        return;
    };
    if was_shown {
        ctx.emit(ToggleCard, newest);
    }
    if let Some(badge) = badge_of(ctx, newest) {
        ctx.emit(SetCount(count), badge);
    }
}

fn newest_card(ctx: &Context<'_, CardGroup>, cards: Handle<Div>) -> Option<NodeId> {
    ctx.tree().children(cards).and_then(|c| c.last().copied())
}

fn card_count(ctx: &Context<'_, CardGroup>, cards: Handle<Div>) -> usize {
    ctx.tree().children(cards).map_or(0, <[NodeId]>::len)
}

fn badge_of(ctx: &Context<'_, CardGroup>, card: NodeId) -> Option<Handle<CountBadge>> {
    ctx.widget::<Card>(card).map(|c| c.badge)
}

fn header_style() -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .align_items(Align::Center)
        .size(percent(100.0), px(size::GROUP_HEADER_HEIGHT))
        .padding(Insets::symmetric(px(space::ROW_X.dp()), px(0.0)))
        .display(Display::Hidden)
}

fn title_style() -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .align_items(Align::Center)
        .grow(1.0)
        .shrink(1.0)
        .min_width(px(0.0))
}

fn clear_style() -> LayoutStyle {
    LayoutStyle::default()
        .center()
        .height(px(size::GROUP_CLEAR_HEIGHT))
        .padding(Insets::symmetric(px(space::GROUP_CLEAR_X.dp()), px(0.0)))
}

fn chevron_style() -> LayoutStyle {
    let before = px(space::GROUP_CLEAR_X.dp());
    LayoutStyle::default()
        .shrink(0.0)
        .padding(Insets::new(px(0.0), px(0.0), px(0.0), before))
}
