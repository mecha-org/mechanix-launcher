use crate::card_body::{CardBody, CardBodyBuilder, ExpandCard, UpdateBody};
use crate::card_drag::{CardDrag, Moved, Settle, SwipeRange};
use crate::card_icon::CardIconBuilder;
use crate::card_options::{
    self, CardOption, CardOptions, CardOptionsBuilder, CardOptionsPressed, HideOptions,
};
use crate::card_time::{CardTimeBuilder, UpdateTime};
use crate::count_badge::{CountBadge, CountBadgeBuilder};
use crate::dbus_spec::{NOTIFICATIONS_EXPIRY, NOTIFIFICATION_DISMISSED};
use crate::group::{CardTapped, GroupState, GroupToggled};
use crate::millis::Millis;
use crate::notification_store::{Entry, Source};
use crate::notify_signal::NotificationSignal::{RemoveNotification, ShowOptions};
use crate::ongoing_dbus::interface::{CardPlace, OngoingKind};
use crate::style::{color, size, space};
use mecha_wayland::prelude::*;
use std::time::Duration;

pub struct CardBuilder {
    pub entry: Entry,
}

pub struct Card {
    pub notification_id: u32,
    drag: CardDrag,
    body: Handle<CardBody>,
    /// Around the text: the navigation item for the notification itself.
    message: Handle<Div>,
    content: Handle<Div>,
    options: Handle<CardOptions>,
    pub badge: Handle<CountBadge>,
}

pub struct UpdateCard(pub Entry);
impl Event for UpdateCard {}

pub struct SnoozeCard(pub Millis);
impl Event for SnoozeCard {}

pub struct ToggleCard;
impl Event for ToggleCard {}

impl Build for CardBuilder {
    type Widget = Card;
}

impl Widget for Card {
    type Builder = CardBuilder;

    fn build(mut b: CardBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .relative()
            .column()
            .width(percent(100.0));
        s.component_mut::<Viewport>(me).unwrap().clip = true;
        *s.component_mut::<NavGroup>(me).unwrap() = NavGroup::geometric().entry(NavEntry::Nearest);

        let content = s.spawn(me, div().style(content_style(0.0)));

        let icon = s.spawn(
            content,
            CardIconBuilder {
                notification: b.entry.id,
            },
        );
        let badge = s.spawn(icon, CountBadgeBuilder { count: 1 });
        let style = s.component::<LayoutStyle>(badge).unwrap().clone();
        *s.component_mut::<LayoutStyle>(badge).unwrap() = badge_position(style);

        let on_expire = move |ctx: &mut Context<'_, Card>, _: &Timeout| {
            ctx.signal(RemoveNotification(b.entry.id, NOTIFICATIONS_EXPIRY));
        };

        let expiry = match b.entry.notification.expire_timeout {
            Some(expiry_timeout) => s.set_timeout(expiry_timeout.duration(), on_expire),
            // we need to handle the timeout in order to trigger it
            // this is passive
            _ => s.add_timeout(Duration::MAX, on_expire),
        };

        let app_actions = std::mem::take(&mut b.entry.notification.actions);
        let body = s.spawn(
            content,
            CardBodyBuilder {
                notification_id: b.entry.id,
                summary: b.entry.notification.summary,
                runs: b.entry.notification.body.into_runs(),
                actions: app_actions,
                ongoing: ongoing_kind(&b.entry.source),
                place: CardPlace::Drawer,
            },
        );
        let message = s
            .widget::<CardBody>(body)
            .expect("the body is built")
            .message();
        let time = s.spawn(
            content,
            CardTimeBuilder {
                received: b.entry.received_time,
            },
        );

        let options = s.spawn(me, CardOptionsBuilder { card: me.id() });
        let divider = s.spawn(
            me,
            div().background(s.color(color::DIVIDER)).style(
                LayoutStyle::default()
                    .size(percent(100.0), px(size::DIVIDER))
                    .shrink(0.0),
            ),
        );

        let id = b.entry.id;
        s.on::<CardOptionsPressed>(me, move |ctx, e| {
            if e.contact.is_some() && ctx.me().drag.was_dragged() {
                return;
            }
            match e.option {
                CardOption::Dismiss => dismiss(ctx, id),
                CardOption::Options => ctx.signal(ShowOptions(id)),
            }
        });

        s.on::<Press>(me, |ctx, e| ctx.me().drag.press(e.contact, e.position))
            .on::<PressMoved>(me, |ctx, e| {
                let range = swipe_range(ctx);
                match ctx.me().drag.update(e.contact, e.position, range) {
                    Moved::Claim => {
                        if ctx.claim_contact(e.contact) {
                            ctx.me().drag.start_swipe();
                        }
                    }
                    Moved::Slide(offset) => set_offset(ctx, offset),
                    Moved::Ignore => {}
                }
            })
            .on::<Release>(me, move |ctx, e| {
                let range = swipe_range(ctx);
                match ctx.me().drag.release(e.contact, range) {
                    Settle::Rest(offset) => set_offset(ctx, offset),
                    Settle::Dismiss => dismiss(ctx, id),
                    Settle::Ignore => {}
                }
            })
            .on::<PressCancelled>(me, |ctx, _| {
                let offset = ctx.me().drag.cancel();
                set_offset(ctx, offset);
            })
            .on::<Clicked>(content.id(), |ctx, _| tap(ctx))
            .clickable(message, |ctx, e| match e.contact {
                Some(_) => tap(ctx),
                None => activate(ctx),
            })
            // By key, what swiping it aside does.
            .on::<NavAdjust>(message, |ctx, e| match e {
                NavAdjust::Left => show_options(ctx),
                NavAdjust::Right => hide_options(ctx),
            })
            .on::<NavMenu>(message, |ctx, _| show_options(ctx))
            .on::<HideOptions>(me, |ctx, _| hide_options(ctx));

        s.on::<UpdateCard>(me, move |ctx, e| {
            let entry = &e.0;
            let update = UpdateBody {
                summary: entry.notification.summary.clone(),
                runs: entry.notification.body.clone().into_runs(),
            };
            ctx.emit(update, body);
            ctx.emit(UpdateTime(entry.received_time), time);
            // The icon follows the store on its own: see `card_icon`.

            // whenever a replacement occurs, the expiry timer would start again,
            match entry.notification.expire_timeout {
                Some(expiry_timeout) => ctx.start_timer_for(expiry, expiry_timeout.duration()),
                // the replacement never expires
                _ => ctx.cancel_timer(expiry),
            };
        });

        s.on::<ExpandCard>(me, move |ctx, e| ctx.emit(ExpandCard(e.0), body));

        s.on::<GroupToggled>(me, move |ctx, e| {
            let line = match e.0 {
                GroupState::Open => color::DIVIDER_EXPANDED,
                GroupState::Closed => color::DIVIDER,
            };
            let line = ctx.color(line);
            ctx.at(divider).unwrap().set_background(line);
            ctx.emit(GroupToggled(e.0), body);
        });

        s.on::<ToggleCard>(me, |ctx, _| {
            let shown = ctx.style().display != Display::Hidden;
            ctx.set_display(if shown {
                Display::Hidden
            } else {
                Display::Flex
            });
        });

        let snooze = s.add_timeout(Duration::MAX, |ctx, _| {
            ctx.component_mut::<LayoutStyle>().unwrap().display = Display::Flex;
        });

        s.on::<SnoozeCard>(me, move |ctx, e| {
            ctx.component_mut::<LayoutStyle>().unwrap().display = Display::Hidden;
            ctx.start_timer_for(snooze, e.0.duration());
            // come back closed
            set_offset(ctx, 0.0);
        });
        Card {
            notification_id: b.entry.id,
            drag: CardDrag::default(),
            body,
            message,
            content,
            options,
            badge,
        }
    }
}

#[cfg(test)]
impl Card {
    pub(crate) fn message(&self) -> NodeId {
        self.message.id()
    }

    pub(crate) fn options(&self) -> NodeId {
        self.options.id()
    }
}

fn tap(ctx: &mut Context<'_, Card>) {
    if ctx.me().drag.was_dragged() {
        return;
    }
    if ctx.me().drag.offset() < 0.0 {
        set_offset(ctx, 0.0);
        return;
    }
    open(ctx);
}

/// The card activated by key: what a tap does, whatever the last press was.
fn activate(ctx: &mut Context<'_, Card>) {
    if ctx.me().drag.offset() < 0.0 {
        hide_options(ctx);
    } else {
        open(ctx);
    }
}

/// Its group opens if this card lies on a stack; else its body answers.
fn open(ctx: &mut Context<'_, Card>) {
    let body = ctx.me().body;
    let Some(cards) = ctx.tree().parent(ctx.handle()) else {
        return;
    };
    ctx.emit(CardTapped { body }, cards);
}

fn show_options(ctx: &mut Context<'_, Card>) {
    let offset = -swipe_range(ctx).open;
    set_offset(ctx, offset);
    let options = ctx.me().options;
    if let Some(first) = ctx.widget(options).map(CardOptions::first) {
        ctx.signal(FocusItem(first));
    }
}

fn hide_options(ctx: &mut Context<'_, Card>) {
    set_offset(ctx, 0.0);
    let message = ctx.me().message;
    ctx.signal(FocusItem(message.id()));
}

fn badge_position(style: LayoutStyle) -> LayoutStyle {
    let half = -size::COUNT_BADGE / 2.0;
    style
        .absolute()
        .inset(Insets::new(px(half), px(half), auto(), auto()))
}

pub(crate) fn content_style(offset: f32) -> LayoutStyle {
    let slide = offset.max(0.0);
    let narrow = (-offset).max(0.0);
    LayoutStyle::default()
        .row()
        .relative()
        .inset(Insets::new(auto(), auto(), auto(), px(slide)))
        .margin(Insets::new(px(0.0), px(narrow), px(0.0), px(0.0)))
        .align_items(Align::Start)
        .min_height(px(size::CARD_MIN_HEIGHT))
        .padding(Insets::symmetric(
            px(space::ROW_X.dp()),
            px(space::ROW_Y.dp()),
        ))
        .gap(px(space::ICON_TO_TEXT.dp()))
}

fn set_offset(ctx: &mut Context<'_, Card>, offset: f32) {
    ctx.me().drag.set_offset(offset);
    let (content, options) = (ctx.me().content, ctx.me().options);
    let fill = if offset < 0.0 {
        ctx.color(color::CARD_SWIPED)
    } else {
        Color::TRANSPARENT
    };
    if let Some(mut n) = ctx.at(content) {
        restyle(&mut n, content_style(offset));
        n.set_background(fill);
    }
    if let Some(mut n) = ctx.at(options) {
        card_options::reveal(&mut n, offset);
    }
}

pub(crate) fn restyle<W: Widget>(n: &mut Context<'_, W>, style: LayoutStyle) {
    if *n.component::<LayoutStyle>().unwrap() != style {
        *n.component_mut::<LayoutStyle>().unwrap() = style;
    }
}

fn swipe_range(ctx: &mut Context<'_, Card>) -> SwipeRange {
    let card = ctx
        .component::<ComputedLayout>()
        .map_or(0.0, |l| l.rect.width());
    let options = ctx.me().options;
    let open = ctx
        .at(options)
        .map_or(0.0, |mut n| card_options::open_width(&mut n));
    SwipeRange { open, card }
}

fn dismiss(ctx: &mut Context<Card>, id: u32) {
    ctx.signal(RemoveNotification(id, NOTIFIFICATION_DISMISSED));
}

pub(crate) fn ongoing_kind(source: &Source) -> Option<OngoingKind> {
    match source {
        Source::Ongoing(kind) => Some(*kind),
        _ => None,
    }
}
