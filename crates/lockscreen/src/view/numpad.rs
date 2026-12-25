//! The PIN's input: a row of dashes, one per digit, and the pad. Three
//! keys a row, hairlines between them; backspace, 0 and the arrow that
//! sends the PIN along the bottom.
//!
//! The pad sizes itself from the space it gets: a share of the screen's
//! height, the four rows sharing it equally, each between [`ROW_MIN`] (a
//! key still easy to hit) and [`ROW_MAX`] (no taller than a key needs).
//! Portrait, it runs edge to edge along the bottom; landscape, it fills the
//! right half, no wider than [`PAD_MAX_W`].

use mecha_wayland::mechanix_widgets::prelude::{
    Button, ButtonBuilder, ButtonContextExt, ButtonSize, ButtonVariant, button,
};
use mecha_wayland::prelude::*;

use super::{BACKGROUND, Entry, Icons, LockView, State};
use crate::unlock::UserInput;

/// A row's height, at the least and the most.
const ROW_MIN: f32 = 44.0;
const ROW_MAX: f32 = 72.0;
/// In portrait, the pad's share of the height under the status bar and the
/// top bar: about the lower half of the screen.
const PORTRAIT_SHARE: f32 = 55.0;
/// The widest the pad gets in landscape.
const PAD_MAX_W: f32 = 480.0;
/// The hairlines between keys.
const LINE: f32 = 1.0;
const ROWS: usize = 4;

/// A PIN dash.
const DASH_W: f32 = 28.0;
const DASH_H: f32 = 2.0;
const DASH_GAP: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    Digit(char),
    Backspace,
    Submit,
}

impl Key {
    fn input(self) -> UserInput {
        match self {
            Key::Digit(d) => UserInput::Text(d.to_string()),
            Key::Backspace => UserInput::Backspace,
            Key::Submit => UserInput::Submit,
        }
    }
}

/// The keys, row by row.
const KEYS: [Key; ROWS * 3] = {
    let d = Key::Digit;
    [
        d('1'),
        d('2'),
        d('3'),
        d('4'),
        d('5'),
        d('6'),
        d('7'),
        d('8'),
        d('9'),
        Key::Backspace,
        d('0'),
        Key::Submit,
    ]
};

/// The pad's nodes.
#[derive(Clone, Copy)]
pub(super) struct Numpad {
    pub(super) pad: Handle<Div>,
    pub(super) keys: [(Key, Handle<Button>); ROWS * 3],
}

/// A key: flat, as wide as its third of the row; lighter hovered or
/// pressed, and outlined when it has the focus (a controller moving
/// between keys).
fn key_button<W: Widget>(s: &mut Spawner<'_, W>, key: Key, icons: Icons) -> ButtonBuilder {
    let b = button()
        .variant(ButtonVariant::Text)
        .size(ButtonSize::XLarge)
        .radius(Corners::all(0.0))
        // The face, filling the key (see `spawn`), its label centred.
        .style(LayoutStyle::default().row().center().grow(1.0))
        .text_color(ColorRole::OnSurface)
        .background(BACKGROUND)
        // Only its label dims.
        .disabled_background(BACKGROUND)
        .pressed_background(s.color(ColorRole::SurfaceContainerHigh))
        .hover_background(s.color(ColorRole::SurfaceContainerLow))
        .focused_background(s.color(ColorRole::SurfaceContainer))
        .focused_border(Insets::all(1.0), s.color(ColorRole::OutlineVariant));
    match key {
        Key::Digit(d) => b.label(d.to_string()),
        Key::Backspace => b.icon(icons.backspace),
        Key::Submit => b.icon(icons.submit),
    }
}

/// The pad's style, for the screen's orientation. The hairlines are the
/// pad's own colour, showing between the keys, and a line along its top.
pub(super) fn pad_style(landscape: bool) -> LayoutStyle {
    let rows = ROWS as f32;
    let tall = |row: f32| px(rows * row + rows * LINE);
    let style = LayoutStyle::default()
        .column()
        .gap(px(LINE))
        .padding(Insets::new(px(LINE), px(0.0), px(0.0), px(0.0)))
        .min_height(tall(ROW_MIN))
        .max_height(tall(ROW_MAX))
        .shrink(0.0);
    if landscape {
        style
            .width(percent(50.0))
            .max_width(px(PAD_MAX_W))
            .height(percent(100.0))
    } else {
        style.width(percent(100.0)).height(percent(PORTRAIT_SHARE))
    }
}

/// The pad, under `parent`, hidden.
pub(super) fn spawn(s: &mut Spawner<'_, LockView>, parent: Handle<Div>) -> Numpad {
    let pad = s.spawn(parent, div().style(pad_style(false).hidden()));
    let line = s.color(ColorRole::OutlineVariant);
    *s.component_mut::<Paint>(pad).unwrap() = Paint::Quad(Quad::new(line));
    s.on_theme(pad, move |ctx| {
        let line = ctx.color(ColorRole::OutlineVariant);
        ctx.set_paint(Paint::Quad(Quad::new(line)));
    });
    let icons = *s.resource::<Icons>();
    // The rows share the pad's height equally.
    let row_style = LayoutStyle::default()
        .row()
        .gap(px(LINE))
        .grow(1.0)
        .flex_basis(px(0.0));
    let mut row = pad;
    let keys = std::array::from_fn(|i| {
        let key = KEYS[i];
        if i % 3 == 0 {
            row = s.spawn(pad, div().style(row_style.clone()));
        }
        let builder = key_button(s, key, icons);
        let b = s.spawn(row, builder);
        // The key itself, a third of the row: a button's builder style is
        // its face's, inside it.
        *s.component_mut::<LayoutStyle>(b).unwrap() = LayoutStyle::default()
            .row()
            .grow(1.0)
            .flex_basis(px(0.0))
            .min_width(px(0.0));
        s.on::<Clicked>(b, move |ctx, _| {
            // Enter on the glance screen, with the focus on a key under it.
            if !ctx.me().glancing() {
                ctx.signal(key.input());
            }
        });
        (key, b)
    });
    Numpad { pad, keys }
}

/// The row of dashes, empty until the PIN's length is known.
pub(super) fn spawn_dashes(s: &mut Spawner<'_, LockView>, parent: Handle<Div>) -> Handle<Div> {
    s.spawn(
        parent,
        div().style(
            LayoutStyle::default()
                .row()
                .gap(px(DASH_GAP))
                .height(px(DASH_H))
                .shrink(0.0),
        ),
    )
}

/// As many dashes in the row as the PIN has digits.
fn match_digits(ctx: &mut Context<'_, LockView>, digits: usize) -> Vec<Handle<Div>> {
    let row = ctx.me().parts.dashes;
    let mut dashes = std::mem::take(&mut ctx.me().dashes);
    for gone in dashes.split_off(digits.min(dashes.len())) {
        ctx.remove(gone);
    }
    while dashes.len() < digits {
        let style = LayoutStyle::default()
            .size(px(DASH_W), px(DASH_H))
            .shrink(0.0);
        dashes.push(ctx.spawn(row, div().style(style)));
    }
    ctx.me().dashes.clone_from(&dashes);
    dashes
}

/// The dashes and the keys, as the model has the PIN.
///
/// - A dash per digit the PIN has, bright as typed; all in the accent
///   while the PIN is checked, all red after a wrong one until a digit is
///   typed. None during a wait: a clock counts it down instead.
/// - The keys: off unless keys are taken; backspace only with something
///   to delete; the arrow, in the accent, once the PIN is whole, unless a
///   whole PIN sends itself.
pub(super) fn sync(ctx: &mut Context<'_, LockView>) {
    let (p, m) = {
        let v = ctx.me();
        (v.parts, v.shown.clone())
    };
    let all = match m.state {
        State::Checking => Some(ColorRole::Primary),
        State::Open { wrong: true } if m.typed == 0 => Some(ColorRole::Error),
        _ => None,
    };
    let lit = ctx.color(all.unwrap_or(ColorRole::OnSurface));
    let unlit = ctx.color(all.unwrap_or(ColorRole::Outline));
    for (i, d) in match_digits(ctx, m.pin_digits).into_iter().enumerate() {
        let color = if i < m.typed { lit } else { unlit };
        ctx.at(d).unwrap().set_paint(Paint::Quad(Quad::new(color)));
    }
    let held = matches!(m.state, State::Held { .. });
    ctx.at(p.dashes)
        .unwrap()
        .set_display(if m.entry == Entry::Pin && !held {
            Display::Flex
        } else {
            Display::Hidden
        });

    let full = m.pin_digits > 0 && m.typed >= m.pin_digits;
    for (key, b) in p.numpad.keys {
        let on = m.state.typing()
            && match key {
                Key::Digit(_) => true,
                Key::Backspace => m.typed > 0,
                Key::Submit => full && !m.auto_submit,
            };
        let mut c = ctx.at(b).unwrap();
        ButtonContextExt::set_disabled(&mut c, !on);
        if key == Key::Submit {
            c.set_text_color(if on {
                ColorRole::Primary
            } else {
                ColorRole::OnSurfaceVariant
            });
        }
    }
}
