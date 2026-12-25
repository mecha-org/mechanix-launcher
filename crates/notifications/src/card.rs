use crate::card_actions::{CardActions, CardActionsBuilder};
use crate::card_drag::{CardDrag, Moved, Settle, open_offset};
use crate::card_icon::{CardIconBuilder, UpdateIcon};
use crate::card_options::{
    self, CardOption, CardOptions, CardOptionsBuilder, CardOptionsPressed, HideOptions,
};
use crate::count_badge::{CountBadge, CountBadgeBuilder};
use crate::dbus_spec::{NOTIFICATIONS_EXPIRY, NOTIFIFICATION_DISMISSED};
use crate::group::{CardGroup, OpenGroup};
use crate::millis::Millis;
use crate::notification_store::Entry;
use crate::notify_signal::NotificationSignal::{RemoveNotification, ShowOptions};
use crate::rich_text::RichTextBuilder;
use crate::rich_text::RichTextExt;
use crate::style::{size, space, text};
use mecha_wayland::mechanix_widgets::prelude::TextContextExt;
use mecha_wayland::mechanix_widgets::{self as mw};
use mecha_wayland::prelude::*;
use std::time::Duration;
use std::time::SystemTime;

pub struct CardBuilder {
    pub entry: Entry,
}

pub struct Card {
    pub notification_id: u32,
    drag: CardDrag,
    /// Shows all its text and its actions.
    expanded: bool,
    /// Around the text: the navigation item for the notification itself.
    body: Handle<Div>,
    content: Handle<Div>,
    options: Handle<CardOptions>,
    pub badge: Handle<CountBadge>,
    pub(crate) actions: Handle<CardActions>,
}

pub struct UpdateCard(pub Entry);
impl Event for UpdateCard {}

pub struct SnoozeCard(pub Millis);
impl Event for SnoozeCard {}

pub struct ToggleCard;
impl Event for ToggleCard {}

pub struct ExpandCard(pub bool);
impl Event for ExpandCard {}

impl Build for CardBuilder {
    type Widget = Card;
}

impl Widget for Card {
    type Builder = CardBuilder;

    fn build(mut b: CardBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() =
            LayoutStyle::default().relative().width(percent(100.0));
        s.component_mut::<Viewport>(me).unwrap().clip = true;
        *s.component_mut::<NavGroup>(me).unwrap() = NavGroup::geometric().entry(NavEntry::Nearest);

        let content = s.spawn(me, div().style(content_style(0.0)));

        let icon = s.spawn(
            content,
            CardIconBuilder {
                image: b.entry.notification.image.take(),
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

        let column = s.spawn(
            content,
            div().style(
                LayoutStyle::default()
                    .column()
                    .gap(px(space::TITLE_TO_BODY.dp()))
                    .grow(1.0)
                    .shrink(1.0)
                    .min_width(px(0.0)),
            ),
        );

        // Apart from the actions under it, which are items of their own.
        let message = s.spawn(
            column,
            div().style(
                LayoutStyle::default()
                    .relative()
                    .column()
                    .gap(px(space::TITLE_TO_BODY.dp()))
                    .width(percent(100.0))
                    .min_width(px(0.0)),
            ),
        );
        let body = s.spawn_with(
            message,
            div().style(
                LayoutStyle::default()
                    .absolute()
                    .inset(Insets::all(px(-size::FOCUS_FRAME))),
            ),
            (NavItem(true),),
        );

        let summary = s.spawn(
            message,
            mw::text(b.entry.notification.summary)
                .variant(text::CARD_TITLE.variant)
                .color(text::CARD_TITLE.color)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis),
        );

        let rich_text = s.spawn(
            message,
            RichTextBuilder {
                runs: b.entry.notification.body.into_runs(),
            },
        );

        let app_actions = std::mem::take(&mut b.entry.notification.actions);
        let actions = s.spawn(
            column,
            CardActionsBuilder {
                card: me.id(),
                slot: column.id(),
                actions: app_actions,
            },
        );
        let time = s.spawn(
            content,
            mw::text(ago(b.entry.received_time))
                .variant(text::CARD_TIME.variant)
                .color(text::CARD_TIME.color)
                .style(LayoutStyle::default().align_self(Align::Start)),
        );

        let options = s.spawn(me, CardOptionsBuilder { card: me.id() });

        let id = b.entry.id;
        s.on::<CardOptionsPressed>(me, move |ctx, e| {
            if e.contact.is_some() && ctx.me().drag.ended_in_swipe() {
                return;
            }
            match (e.option, e.anchor) {
                (CardOption::Dismiss, _) => dismiss(ctx, id),
                (CardOption::Options, Some(anchor)) => {
                    ctx.signal(ShowOptions(id, anchor));
                }
                (CardOption::Options, None) => {}
            }
        });

        s.on::<Press>(me, |ctx, e| ctx.me().drag.press(e.contact, e.position))
            .on::<PressMoved>(me, |ctx, e| {
                let w = width(ctx);
                match ctx.me().drag.update(e.contact, e.position, w) {
                    Moved::Claim(swiping) => {
                        if ctx.claim_contact(e.contact) {
                            ctx.me().drag.start_swipe(swiping);
                        }
                    }
                    Moved::Slide(offset) => set_offset(ctx, offset),
                    Moved::Ignore => {}
                }
            })
            .on::<Release>(me, move |ctx, e| {
                let w = width(ctx);
                match ctx.me().drag.release(e.contact, e.position, w) {
                    Settle::Rest(offset) => set_offset(ctx, offset),
                    Settle::Dismiss => dismiss(ctx, id),
                    Settle::Expand => ctx.emit(ExpandCard(true), me),
                    Settle::Collapse => ctx.emit(ExpandCard(false), me),
                    Settle::Ignore => {}
                }
            })
            .on::<PressCancelled>(me, |ctx, _| {
                let offset = ctx.me().drag.cancel();
                set_offset(ctx, offset);
            })
            .on::<Clicked>(content.id(), |ctx, _| tap(ctx))
            .on::<Clicked>(body.id(), |ctx, e| match e.contact {
                Some(_) => tap(ctx),
                None => activate(ctx),
            })
            // By key, what swiping it aside does.
            .on::<NavAdjust>(body.id(), |ctx, e| match e {
                NavAdjust::Left => show_options(ctx),
                NavAdjust::Right => hide_options(ctx),
            })
            .on::<NavMenu>(body.id(), |ctx, _| show_options(ctx))
            .on::<HideOptions>(me, |ctx, _| hide_options(ctx));

        s.on::<UpdateCard>(me, move |ctx, e| {
            let entry = &e.0;
            ctx.at(summary)
                .unwrap()
                .set_text(entry.notification.summary.clone());

            ctx.at(rich_text)
                .unwrap()
                .set_run(entry.notification.body.clone().into_runs());
            // TODO: update the body's runs
            ctx.at(time).unwrap().set_text(ago(entry.received_time));

            ctx.emit(UpdateIcon(entry.notification.image.clone()), icon);

            // whenever a replacement occurs, the expiry timer would start again,
            match entry.notification.expire_timeout {
                Some(expiry_timeout) => ctx.start_timer_for(expiry, expiry_timeout.duration()),
                // the replacement never expires
                _ => ctx.cancel_timer(expiry),
            };
        });

        s.on::<ExpandCard>(me, move |ctx, e| {
            ctx.me().expanded = e.0;
            let wrap = if e.0 {
                TextWrap::Word
            } else {
                TextWrap::NoWrap
            };
            TextContextExt::set_wrap(&mut ctx.at(summary).unwrap(), wrap);
            ctx.at(rich_text).unwrap().set_text_wrap(wrap);

            let actions = ctx.me().actions;
            show(ctx, actions, e.0);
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
            expanded: false,
            body,
            content,
            options,
            badge,
            actions,
        }
    }
}

#[cfg(test)]
impl Card {
    pub(crate) fn body(&self) -> NodeId {
        self.body.id()
    }

    pub(crate) fn options(&self) -> NodeId {
        self.options.id()
    }
}

fn tap(ctx: &mut Context<'_, Card>) {
    if ctx.me().drag.ended_in_swipe() {
        return;
    }
    if ctx.me().drag.offset() < 0.0 {
        set_offset(ctx, 0.0);
        return;
    }
    let me = ctx.handle();
    if let Some(cards) = ctx.tree().parent(me) {
        ctx.emit(OpenGroup, cards);
    }
}

/// The card activated by key: a stack opens, as on a tap. Any other card
/// unfolds or folds, which by touch is a swipe down or up.
fn activate(ctx: &mut Context<'_, Card>) {
    let me = ctx.handle();
    if ctx.me().drag.offset() < 0.0 {
        hide_options(ctx);
    } else if let Some(cards) = stack_of(ctx) {
        ctx.emit(OpenGroup, cards);
    } else {
        let expand = !ctx.me().expanded;
        ctx.emit(ExpandCard(expand), me);
    }
}

/// The list of cards this one lies on top of, if it does.
fn stack_of(ctx: &Context<'_, Card>) -> Option<NodeId> {
    let cards = ctx.tree().parent(ctx.handle())?;
    let group = ctx.widget::<CardGroup>(ctx.tree().parent(cards)?)?;
    let count = ctx.tree().children(cards)?.len();
    group.is_stack(count).then_some(cards)
}

fn show_options(ctx: &mut Context<'_, Card>) {
    let offset = -open_offset(width(ctx));
    set_offset(ctx, offset);
    let options = ctx.me().options;
    if let Some(first) = ctx.widget(options).map(CardOptions::first) {
        ctx.signal(FocusItem(first));
    }
}

fn hide_options(ctx: &mut Context<'_, Card>) {
    set_offset(ctx, 0.0);
    let body = ctx.me().body;
    ctx.signal(FocusItem(body.id()));
}

pub(crate) fn show<W: Widget>(ctx: &mut Context<'_, Card>, node: Handle<W>, shown: bool) {
    let Some(mut n) = ctx.at(node) else {
        return;
    };
    n.set_display(if shown {
        Display::Flex
    } else {
        Display::Hidden
    });
}

// TODO: It needs to update each minute
// currently until a new notification arrives,
// the card won't update the time
fn ago(t: SystemTime) -> String {
    let secs = SystemTime::now()
        .duration_since(t)
        .unwrap_or_default()
        .as_secs();
    match secs {
        0..60 => "now".into(),
        60..3_600 => format!("{}m", secs / 60),
        3_600..86_400 => format!("{}h", secs / 3_600),
        _ => format!("{}d", secs / 86_400),
    }
}

fn badge_position(style: LayoutStyle) -> LayoutStyle {
    let half = -size::COUNT_BADGE / 2.0;
    style
        .absolute()
        .inset(Insets::new(px(half), px(half), auto(), auto()))
}

fn content_style(offset: f32) -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .relative()
        .inset(Insets::new(auto(), auto(), auto(), px(offset)))
        .align_items(Align::Center)
        .width(percent(100.0))
        .min_height(px(size::CARD_MIN_HEIGHT))
        .padding(Insets::all(px(space::CARD_PAD.dp())))
        .gap(px(space::ICON_TO_TEXT.dp()))
}

fn set_offset(ctx: &mut Context<'_, Card>, offset: f32) {
    ctx.me().drag.set_offset(offset);
    let (content, options) = (ctx.me().content, ctx.me().options);
    if let Some(mut n) = ctx.at(content) {
        restyle(&mut n, content_style(offset));
    }
    let w = width(ctx);
    if let Some(mut n) = ctx.at(options) {
        card_options::reveal(&mut n, offset, w);
    }
}

pub(crate) fn restyle<W: Widget>(n: &mut Context<'_, W>, style: LayoutStyle) {
    if *n.component::<LayoutStyle>().unwrap() != style {
        *n.component_mut::<LayoutStyle>().unwrap() = style;
    }
}

fn width(ctx: &mut Context<'_, Card>) -> f32 {
    ctx.component::<ComputedLayout>()
        .map_or(0.0, |l| l.rect.width())
}

fn dismiss(ctx: &mut Context<Card>, id: u32) {
    ctx.signal(RemoveNotification(id, NOTIFIFICATION_DISMISSED));
}
