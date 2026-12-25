//! The entry's top bar: on the left the switch to the other method, or
//! in the greeter icon buttons opening the account and session pickers;
//! the padlock on the right, which goes back to the glance screen.

use mecha_wayland::mechanix_widgets::prelude::{
    Button, ButtonContextExt, ButtonSize, ButtonVariant, Text, TextContextExt, TextOverflow,
    TextVariant, button, text,
};
use mecha_wayland::prelude::*;
use prompt::picker::{OpenPicker, PickerItem};

use super::{EDGE, Icons, LockView};
use crate::auth::Method;
use crate::unlock::UserInput;

/// The bar's height, and the padlock's corner's side: easy to hit.
const BAR: f32 = 48.0;
/// Tap target width for the greeter's icon buttons.
const ICON_TAP: f32 = 44.0;
/// Size of the greeter's Phosphor icons.
const ICON_SIZE: f32 = 20.0;
/// Dimmed icon opacity while an answer is being checked.
const DISABLED_OPACITY: f32 = 0.35;

/// [`OpenPicker::tag`] values for the greeter's pickers.
pub(super) const PICK_ACCOUNT: u32 = 1;
pub(super) const PICK_SESSION: u32 = 2;

/// The bar's parts.
pub(super) struct Top {
    pub switch: Handle<Button>,
    pub account: Handle<Div>,
    pub account_icon: Handle<Icon>,
    pub account_name: Handle<Text>,
    pub session: Handle<Div>,
    pub session_icon: Handle<Icon>,
    pub padlock: Handle<Icon>,
}

fn text_button(s: &mut Spawner<'_, LockView>, parent: Handle<Div>) -> Handle<Button> {
    s.spawn(
        parent,
        button()
            .variant(ButtonVariant::Text)
            .size(ButtonSize::Small)
            .text_color(ColorRole::OnSurface)
            .padding(Insets::all(px(0.0)))
            .label(""),
    )
}

fn icon_button(
    s: &mut Spawner<'_, LockView>,
    parent: Handle<Div>,
    sprite: SpriteId,
) -> (Handle<Div>, Handle<Icon>) {
    let slot = s.spawn(
        parent,
        div().style(
            LayoutStyle::default()
                .size(px(ICON_TAP), px(BAR))
                .align_items(Align::Center)
                .justify(Justify::Center)
                .shrink(0.0)
                .hidden(),
        ),
    );
    let glyph = s.spawn(
        slot,
        icon(sprite)
            .size(Size::new(ICON_SIZE, ICON_SIZE))
            .color(s.color(ColorRole::OnSurface)),
    );
    (slot, glyph)
}

pub(super) fn spawn(s: &mut Spawner<'_, LockView>, entry: Handle<Div>) -> Top {
    let top = s.spawn(
        entry,
        div().style(
            LayoutStyle::default()
                .row()
                .justify(Justify::SpaceBetween)
                .align_items(Align::Center)
                .width(percent(100.0))
                .height(px(BAR))
                .padding(Insets::symmetric(px(EDGE), px(0.0)))
                .shrink(0.0),
        ),
    );
    let left = s.spawn(
        top,
        div().style(
            LayoutStyle::default()
                .row()
                .align_items(Align::Center)
                .shrink(1.0)
                .min_width(px(0.0)),
        ),
    );
    let switch = text_button(s, left);
    s.on::<Clicked>(switch, |ctx, _| {
        if let Some(m) = ctx.me().shown.switch {
            ctx.signal(UserInput::Switch(m));
        }
    });
    let icons = *s.resource::<Icons>();
    let account = s.spawn(
        left,
        div().style(
            LayoutStyle::default()
                .row()
                .align_items(Align::Center)
                .height(px(BAR))
                .column_gap(px(4.0))
                .shrink(1.0)
                .min_width(px(0.0))
                .hidden(),
        ),
    );
    let account_icon_slot = s.spawn(
        account,
        div().style(
            LayoutStyle::default()
                .size(px(ICON_TAP), px(BAR))
                .align_items(Align::Center)
                .justify(Justify::Center)
                .shrink(0.0),
        ),
    );
    let account_icon = s.spawn(
        account_icon_slot,
        icon(icons.user)
            .size(Size::new(ICON_SIZE, ICON_SIZE))
            .color(s.color(ColorRole::OnSurface)),
    );
    let account_name = s.spawn(
        account,
        text("")
            .variant(TextVariant::BodyMedium)
            .color(ColorRole::OnSurface)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis)
            .style(LayoutStyle::default().shrink(1.0).min_width(px(0.0))),
    );
    s.clickable(account, |ctx, _| open_picker(ctx, PICK_ACCOUNT));

    let right = s.spawn(
        top,
        div().style(
            LayoutStyle::default()
                .row()
                .align_items(Align::Center)
                .shrink(0.0),
        ),
    );
    let (session, session_icon) = icon_button(s, right, icons.desktop);
    s.clickable(session, |ctx, _| open_picker(ctx, PICK_SESSION));
    let corner = s.spawn(
        right,
        div().style(
            LayoutStyle::default()
                .size(px(BAR), px(BAR))
                .align_items(Align::Center)
                .justify(Justify::Center)
                .shrink(0.0),
        ),
    );
    let padlock = s.spawn(
        corner,
        icon(icons.lock).color(s.color(ColorRole::OnSurface)),
    );
    s.clickable(corner, |ctx, _| ctx.signal(UserInput::Collapse));
    Top {
        switch,
        account,
        account_icon,
        account_name,
        session,
        session_icon,
        padlock,
    }
}

fn open_picker(ctx: &mut Context<'_, LockView>, tag: u32) {
    if ctx.me().shown.state.answering() {
        return;
    }
    let icons = *ctx.resource::<Icons>();
    let event = {
        let g = &ctx.me().shown.greeter;
        match tag {
            PICK_ACCOUNT if !g.accounts.is_empty() => OpenPicker {
                tag,
                title: "Switch user".into(),
                subtitle: None,
                empty: None,
                items: g
                    .accounts
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        PickerItem::new(name)
                            .icon(icons.user)
                            .selected(i == g.account)
                    })
                    .collect(),
            },
            PICK_SESSION if !g.sessions.is_empty() => OpenPicker {
                tag,
                title: "Session".into(),
                subtitle: None,
                empty: None,
                items: g
                    .sessions
                    .iter()
                    .enumerate()
                    .map(|(i, (_, name))| {
                        PickerItem::new(name)
                            .icon(icons.desktop)
                            .selected(i == g.session)
                    })
                    .collect(),
            },
            _ => return,
        }
    };
    ctx.me().picker_open = true;
    super::sync_interaction(ctx, false);
    let picker = ctx.me().picker;
    ctx.emit(event, picker);
}

fn display(shown: bool) -> Display {
    if shown {
        Display::Flex
    } else {
        Display::Hidden
    }
}

/// The switch names the other method, the greeter shows the current user
/// and opens its pickers, and the padlock goes back to the glance screen;
/// everything dims while an answer is out.
pub(super) fn sync(ctx: &mut Context<'_, LockView>) {
    let (p, m) = {
        let v = ctx.me();
        (v.parts, v.shown.clone())
    };
    let answering = m.state.answering();
    {
        let mut sw = ctx.at(p.switch).unwrap();
        sw.set_label(match m.switch {
            Some(Method::Pin) => "USE PIN",
            Some(Method::Password) => "USE PASSWORD",
            None => "",
        });
        ButtonContextExt::set_disabled(&mut sw, m.switch.is_none() || answering);
        sw.set_display(display(m.switch.is_some()));
    }
    let icon_color = {
        let c = ctx.color(ColorRole::OnSurface);
        if answering {
            c.with_alpha(DISABLED_OPACITY)
        } else {
            c
        }
    };
    let account_shown = !m.greeter.account_name.is_empty();
    {
        let mut account = ctx.at(p.account).unwrap();
        account.set_display(display(account_shown));
        // The name alone, with no other to pick, isn't a control.
        let item = NavItem(!m.greeter.accounts.is_empty());
        account.component_mut::<NavItem>().unwrap().set_if_neq(item);
    }
    ctx.at(p.account_icon).unwrap().set_color(icon_color);
    {
        let mut name = ctx.at(p.account_name).unwrap();
        name.set_text(m.greeter.account_name.clone());
        name.set_color(icon_color);
    }
    ctx.at(p.session)
        .unwrap()
        .set_display(display(!m.greeter.sessions.is_empty()));
    ctx.at(p.session_icon).unwrap().set_color(icon_color);
    ctx.at(p.padlock).unwrap().set_color(icon_color);
}
