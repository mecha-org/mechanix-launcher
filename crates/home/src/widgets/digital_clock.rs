//! A flip-clock style [`ItemContent`]: two split-flap cards, hours and
//! minutes.
//!
//! The division of ownership is the whole contract: `HomeItem` owns the
//! root's OUTER box, while this widget owns its internals. The root is left
//! unpainted and fills whatever area the item is given; the *core* of the
//! widget (the two cards) is kept at the design's fixed 2:1 ratio with
//! `aspect_ratio`, centred, and scaled to the largest size that fits. Any
//! leftover area stays empty.
//!
//! All geometry inside the core is in percentages of the design, so layout
//! alone scales it. Only the font size can't be a percentage: it follows the
//! core's computed width. The gaps between the halves and between the cards
//! are real empty space: the halves are separate clipped nodes, so whatever
//! is behind the widget shows through.

use chrono::Local;
use mecha_wayland::mechanix_widgets::prelude::{
    ClockInterval, Text, TextContextExt, TextVariant, text,
};
use mecha_wayland::prelude::*;

use crate::items::HomeItem;
use crate::items::content::ItemContent;

/// Design size of the core, in design pixels (2:1).
const DESIGN_W: f32 = 179.0;
const DESIGN_H: f32 = 86.0;
/// The gap between the two cards.
const CARD_GAP: f32 = 5.0;
/// The empty seam between a card's top and bottom halves.
const SEAM: f32 = 2.0;
const HALF_H: f32 = (DESIGN_H - SEAM) / 2.0;
/// Digit font size that gives the design's digit height.
const FONT_SIZE: f32 = 45.0;

const TOP_COLOR: ColorRole = ColorRole::SurfaceContainerHigh;
const BOTTOM_COLOR: ColorRole = ColorRole::SurfaceContainer;
const DIGIT_COLOR: ColorRole = ColorRole::OnSurface;

/// A flip clock: local time, live, as `HH` and `MM` split-flap cards.
pub struct DigitalClock;

/// `part` of `whole`, as a percentage.
fn pct(part: f32, whole: f32) -> Val {
    percent(part / whole * 100.0)
}

/// As wide as the root allows, never taller than it, always 2:1.
fn core_style() -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .column_gap(pct(CARD_GAP, DESIGN_W))
        .width(percent(100.0))
        .max_height(percent(100.0))
        .aspect_ratio(DESIGN_W / DESIGN_H)
        .shrink(0.0)
}

/// An equal share of the main axis: a card in the core, a half in a card.
fn share() -> LayoutStyle {
    LayoutStyle::default().grow(1.0).flex_basis(px(0.0))
}

fn card_style() -> LayoutStyle {
    share().column().row_gap(pct(SEAM, DESIGN_H))
}

/// The digits are centred in the *whole* card; the bottom half shows the
/// same box shifted up so its own clip reveals the lower part. Percentages
/// are of the half.
fn holder_style(bottom: bool) -> LayoutStyle {
    let top = if bottom {
        pct(-(HALF_H + SEAM), HALF_H)
    } else {
        px(0.0)
    };
    LayoutStyle::default()
        .absolute()
        .inset(Insets::new(top, auto(), auto(), px(0.0)))
        .size(percent(100.0), pct(DESIGN_H, HALF_H))
        .center()
}

/// The current hour and minute, zero-padded.
fn now_strings() -> [String; 2] {
    let now = Local::now();
    [now.format("%H").to_string(), now.format("%M").to_string()]
}

/// Writes the current time into all four digit texts.
fn refresh(ctx: &mut Context<'_, HomeItem>, texts: &[[Handle<Text>; 2]; 2]) {
    let strings = now_strings();
    for (card, string) in texts.iter().zip(strings) {
        for &half in card {
            if let Some(mut t) = ctx.at(half) {
                t.set_text(string.clone());
            }
        }
    }
}

impl ItemContent for DigitalClock {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        // No position, no size, no insets on the root: HomeItem assigns the
        // outer box after this returns. Unpainted, so any area the 2:1 core
        // doesn't use stays empty.
        let root = s.spawn(parent, div().style(LayoutStyle::default().center()));
        *s.component_mut::<Paint>(root).unwrap() = Paint::None;

        let core = s.spawn(root, div().style(core_style()));

        // Hours, then minutes. Each half owns a text showing the same value;
        // the half's clip decides which part of it is visible.
        let texts = now_strings().map(|string| {
            let card = s.spawn(core, div().style(card_style()));
            [(false, TOP_COLOR), (true, BOTTOM_COLOR)].map(|(bottom, color)| {
                let half = s.spawn(card, div().style(share()));
                *s.component_mut::<Paint>(half).unwrap() = Paint::Quad(Quad::new(s.color(color)));
                *s.component_mut::<Viewport>(half).unwrap() = Viewport {
                    clip: true,
                    ..Default::default()
                };

                let holder = s.spawn(half, div().style(holder_style(bottom)));
                s.spawn(
                    holder,
                    text(&string)
                        .variant(TextVariant::HeadlineMedium)
                        .size(FONT_SIZE)
                        .weight(FontWeight::Regular)
                        .color(DIGIT_COLOR)
                        // Trim to the digits' height so they centre optically.
                        .vertical_trim(VerticalTrim::CapHeight),
                )
            })
        });

        // One timer for all four texts, re-armed at every wall-clock minute
        // boundary. The app needs RingModule and TimerModule installed.
        s.set_timeout(ClockInterval::Minute.until_next(), move |ctx, e| {
            refresh(ctx, &texts);
            ctx.start_timer_for(e.id, ClockInterval::Minute.until_next());
        });

        // Layout scales the cards; the font follows the core's width. Text
        // size never feeds back into the core's size, so this can't loop.
        s.on::<OnChanged<ComputedLayout>>(core, move |ctx, _| {
            let Some(width) = ctx
                .at(core)
                .and_then(|c| c.component::<ComputedLayout>().map(|l| l.rect.width()))
            else {
                return;
            };
            let size = FONT_SIZE * width / DESIGN_W;
            if size > 0.0 && size.is_finite() {
                for &t in texts.iter().flatten() {
                    if let Some(mut t) = ctx.at(t) {
                        t.set_size(size);
                    }
                }
            }
        });

        root
    }
}
