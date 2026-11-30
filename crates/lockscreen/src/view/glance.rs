//! The glance screen: the time and date low on the left, the swipe hint
//! along the bottom, over the entry and as large. A swipe up anywhere on
//! it follows the finger; let go far enough, the entry under it shows at
//! once, or it unlocks when no method is set; short, it is back in place
//! at once, as the shell's own swipes are.
//!
//! It follows the finger by its slider's scroll, which moves only what is
//! drawn and hit, so a drag lays nothing out.

use mecha_wayland::mechanix_widgets::prelude::{ClockInterval, clock, text};
use mecha_wayland::prelude::*;

use super::swipe::Swiped;
use super::{BACKGROUND, EDGE, Entry, Icons, LABEL, LockView};
use crate::unlock::UserInput;

const TIME: f32 = 80.0;
const DATE: f32 = 14.0;

/// The glance screen, in its slider: the slider is what hides and scrolls.
pub(super) fn spawn(s: &mut Spawner<'_, LockView>, stage: Handle<Div>) -> Handle<Div> {
    let slider = s.spawn(
        stage,
        div().style(
            LayoutStyle::default()
                .absolute()
                .inset(Insets::all(px(0.0))),
        ),
    );
    let glance = s.spawn(
        slider,
        div().style(
            LayoutStyle::default()
                .absolute()
                .inset(Insets::all(px(0.0)))
                .column()
                .justify(Justify::End)
                .gap(px(32.0))
                .padding(Insets::all(px(EDGE * 1.5))),
        ),
    );
    // Black, so the entry under it shows only where the finger pulls it up.
    *s.component_mut::<Paint>(glance).unwrap() = Paint::Quad(Quad::new(BACKGROUND));
    let time = s.spawn(
        glance,
        div().style(LayoutStyle::default().column().gap(px(4.0)).shrink(0.0)),
    );
    s.spawn(
        time,
        clock("%H:%M")
            .interval(ClockInterval::Minute)
            .size(TIME)
            .color(ColorRole::OnSurface),
    );
    s.spawn(
        time,
        clock("%A %d %b")
            .interval(ClockInterval::Day)
            .size(DATE)
            .color(ColorRole::OnSurface),
    );
    // An arrow, then the words.
    let hint = s.spawn(
        glance,
        div().style(
            LayoutStyle::default()
                .row()
                .justify(Justify::Center)
                .align_items(Align::Center)
                .gap(px(6.0))
                .width(percent(100.0))
                .shrink(0.0),
        ),
    );
    let up = s.resource::<Icons>().up;
    s.spawn(hint, icon(up).color(s.color(ColorRole::OnSurfaceVariant)));
    s.spawn(
        hint,
        text("SWIPE UP TO UNLOCK")
            .size(LABEL)
            .color(ColorRole::OnSurfaceVariant)
            .wrap(TextWrap::NoWrap),
    );

    s.on::<Press>(glance, |ctx, e| {
        if ctx.me().glancing() {
            ctx.me().swipe.press(e.contact, e.position);
        }
    })
    .on::<PressMoved>(glance, |ctx, e| {
        let size = ctx.me().size;
        if let Swiped::Follow(up) = ctx.me().swipe.moved(e.contact, e.position, size) {
            ctx.claim_contact(e.contact);
            scroll(ctx, up);
            // The method starts while the swipe goes on, so it has asked by
            // the time the input shows. Only the first one counts.
            ctx.signal(UserInput::Reveal);
        }
    })
    .on::<Release>(glance, |ctx, e| {
        let size = ctx.me().size;
        let swiped = ctx.me().swipe.release(e.contact, e.position, size);
        if matches!(swiped, Swiped::Commit | Swiped::Rest) {
            scroll(ctx, 0.0);
        }
        if swiped == Swiped::Commit {
            let unlock = ctx.me().shown.entry == Entry::Unlock;
            ctx.signal(if unlock {
                UserInput::Submit
            } else {
                UserInput::Expand
            });
        }
    })
    .on::<PressCancelled>(glance, |ctx, e| {
        if ctx.me().swipe.cancel(e.contact) {
            scroll(ctx, 0.0);
        }
    });
    slider
}

/// Put the glance screen `up` px above where it rests.
fn scroll(ctx: &mut Context<'_, LockView>, up: f32) {
    let slider = ctx.me().parts.slider;
    *ctx.at(slider).unwrap().component_mut::<Viewport>().unwrap() = Viewport {
        clip: false,
        scroll: Point::new(0.0, up),
    };
}
