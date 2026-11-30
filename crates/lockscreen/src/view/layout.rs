//! Where the view's parts go, for the screen's orientation (the launcher's
//! one [`Orientation`]) and what it shows. Nothing is sized for a
//! particular screen: the numpad takes a share of the height within limits
//! (see [`numpad`](super::numpad)), the rest flexes around fixed touch
//! targets.
//!
//! The status bar is across the top of both screens. The entry is laid out
//! all along, under the glance screen, so a swipe up uncovers it.
//!
//! - The entry, portrait: the top bar, what is asked and the answer under
//!   it, and the numpad edge to edge along the bottom.
//! - The entry, landscape: the top bar, then what is asked on the left and
//!   the numpad on the right, centred.
//! - With the keyboard up, either way: a column ending in the keyboard,
//!   which needs the width.

use mecha_wayland::prelude::*;
use screen::Orientation;

use super::numpad::pad_style;
use super::{EDGE, Entry, LockView};

/// Set a node's style, keeping its display.
fn restyle<V: Widget>(ctx: &mut Context<'_, LockView>, node: Handle<V>, style: LayoutStyle) {
    let mut c = ctx.at(node).unwrap();
    let display = c.style().display;
    c.set_style(style.display(display));
}

/// Lay the view out for the screen's orientation and what it shows.
pub(super) fn layout(ctx: &mut Context<'_, LockView>) {
    let v = ctx.me();
    let numpad = v.shown.entry == Entry::Pin;
    let glancing = v.glancing();
    let keys_up = v.keys_shown();
    let p = v.parts;
    let side_by_side = numpad && ctx.resource::<Orientation>().is_landscape();

    ctx.at(p.slider).unwrap().set_display(if glancing {
        Display::Flex
    } else {
        Display::Hidden
    });

    // What is asked, the dashes or the field, and the line under them:
    // from the top in portrait, centred beside the numpad in landscape.
    let content = LayoutStyle::default()
        .width(percent(100.0))
        .grow(1.0)
        .min_height(px(0.0));
    let main = LayoutStyle::default()
        .column()
        .align_items(Align::Center)
        .gap(px(EDGE))
        .padding(Insets::new(px(EDGE * 1.5), px(EDGE), px(EDGE), px(EDGE)))
        .grow(1.0)
        .shrink(1.0)
        .flex_basis(px(0.0))
        .min_height(px(0.0))
        .min_width(px(0.0));
    if side_by_side {
        restyle(ctx, p.content, content.row().align_items(Align::Center));
        restyle(ctx, p.main, main.justify(Justify::Center));
    } else {
        restyle(ctx, p.content, content.column());
        restyle(ctx, p.main, main.justify(Justify::Start));
    }

    let pad = p.numpad.pad;
    restyle(ctx, pad, pad_style(side_by_side));
    ctx.at(pad).unwrap().set_display(if numpad {
        Display::Flex
    } else {
        Display::Hidden
    });
    // Out of the column while the keys hide: empty, it would still be
    // spaced in.
    ctx.at(p.keyboard).unwrap().set_display(if keys_up {
        Display::Flex
    } else {
        Display::Hidden
    });
}
