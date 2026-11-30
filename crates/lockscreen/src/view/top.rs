//! The entry's top bar: the switch to the other method on the left, the
//! padlock on the right, which goes back to the glance screen.

use mecha_wayland::mechanix_widgets::prelude::{
    Button, ButtonContextExt, ButtonSize, ButtonVariant, button,
};
use mecha_wayland::prelude::*;

use super::{EDGE, Icons, LockView, State};
use crate::auth::Method;
use crate::unlock::UserInput;

/// The bar's height, and the padlock's corner's side: easy to hit.
const BAR: f32 = 48.0;

pub(super) fn spawn(
    s: &mut Spawner<'_, LockView>,
    entry: Handle<Div>,
) -> (Handle<Button>, Handle<Icon>) {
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
    let switch = s.spawn(
        top,
        button()
            .variant(ButtonVariant::Text)
            .size(ButtonSize::Small)
            .text_color(ColorRole::OnSurface)
            .padding(Insets::all(px(0.0)))
            .label(""),
    );
    s.on::<Clicked>(switch, |ctx, _| {
        if let Some(m) = ctx.me().shown.switch {
            ctx.signal(UserInput::Switch(m));
        }
    });
    let corner = s.spawn(
        top,
        div().style(
            LayoutStyle::default()
                .size(px(BAR), px(BAR))
                .align_items(Align::Center)
                .justify(Justify::End)
                .shrink(0.0),
        ),
    );
    let lock = s.resource::<Icons>().lock;
    let padlock = s.spawn(
        corner,
        icon(lock).color(s.color(ColorRole::OnSurfaceVariant)),
    );
    s.on::<Clicked>(corner, |ctx, _| ctx.signal(UserInput::Collapse));
    (switch, padlock)
}

/// The switch names the other method, off while an answer is out; the
/// padlock is in the accent while the answer is checked.
pub(super) fn sync(ctx: &mut Context<'_, LockView>) {
    let (p, switch, state) = {
        let v = ctx.me();
        (v.parts, v.shown.switch, v.shown.state)
    };
    {
        let mut sw = ctx.at(p.switch).unwrap();
        sw.set_label(match switch {
            Some(Method::Pin) => "USE PIN",
            Some(Method::Password) => "USE PASSWORD",
            None => "",
        });
        ButtonContextExt::set_disabled(&mut sw, switch.is_none() || state.answering());
    }
    let padlock = ctx.color(if state == State::Checking {
        ColorRole::Primary
    } else {
        ColorRole::OnSurfaceVariant
    });
    ctx.at(p.padlock).unwrap().set_color(padlock);
}
