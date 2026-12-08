//! A daily date card [`ItemContent`]: month and year along the top, the day
//! of the month large in the middle, and the weekday underneath.
//!
//! Same contract as [`DigitalClock`](super::DigitalClock): `HomeItem` owns the
//! root's OUTER box, this widget owns its internals. The root is unpainted
//! and fills the item; the *core* (the card) is kept square with
//! `aspect_ratio`, centred, and scaled to the largest size that fits. At a
//! square item it fills the whole area; otherwise it fits the item's width
//! or height and the leftover stays empty.
//!
//! The core is a padded column: the top row sits on the top padding, the
//! weekday on the bottom padding, and `SpaceBetween` puts the day exactly
//! between them, so the two gaps are always equal. Padding is a percentage
//! of the design, so layout alone scales it. Only font sizes can't be
//! percentages: they follow the core's computed width.
//!
//! Colours come from theme roles so they stay in step with the launcher.

use chrono::Local;
use mecha_wayland::mechanix_widgets::prelude::{
    ClockInterval, Text, TextContextExt, TextVariant, text,
};
use mecha_wayland::prelude::*;

use crate::items::HomeItem;
use crate::items::content::ItemContent;

/// Design size of the (square) core, in design pixels.
const DESIGN: f32 = 88.0;
/// Padding between the card's edges and its content.
const PADDING: f32 = 8.0;
/// Font sizes that give the design's cap heights.
const LABEL_SIZE: f32 = 12.0;
const DAY_SIZE: f32 = 29.0;

const CARD_COLOR: ColorRole = ColorRole::SurfaceContainer;
const LABEL_COLOR: ColorRole = ColorRole::OnSurfaceVariant;
const DAY_COLOR: ColorRole = ColorRole::OnSurface;
const WEEKDAY_COLOR: ColorRole = ColorRole::Primary;

/// A daily calendar card: today's date, live, rolling over at local midnight.
pub struct DailyCalendar;

/// `part` of the design, as a percentage of the core.
fn pct(part: f32) -> Val {
    percent(part / DESIGN * 100.0)
}

/// As wide as the root allows, never taller than it, always 1:1. Padding
/// percentages resolve against the width, which equals the height here.
fn core_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .justify(Justify::SpaceBetween)
        .padding_all(pct(PADDING))
        .width(percent(100.0))
        .max_height(percent(100.0))
        .aspect_ratio(1.0)
        .shrink(0.0)
}

/// Month on the left, year on the right.
fn top_row_style() -> LayoutStyle {
    LayoutStyle::default().row().justify(Justify::SpaceBetween)
}

/// Which line a text is, so a resize knows its design font size.
#[derive(Clone, Copy)]
enum Line {
    Month,
    Year,
    Day,
    Weekday,
}

impl Line {
    const ALL: [Line; 4] = [Line::Month, Line::Year, Line::Day, Line::Weekday];

    fn size(self) -> f32 {
        match self {
            Line::Day => DAY_SIZE,
            _ => LABEL_SIZE,
        }
    }

    fn color(self) -> ColorRole {
        match self {
            Line::Month | Line::Year => LABEL_COLOR,
            Line::Day => DAY_COLOR,
            Line::Weekday => WEEKDAY_COLOR,
        }
    }
}

/// Today's month, year, day and weekday, in [`Line::ALL`] order.
fn now_strings() -> [String; 4] {
    let now = Local::now();
    [
        now.format("%b").to_string().to_uppercase(),
        now.format("%Y").to_string(),
        now.format("%-d").to_string(),
        now.format("%a").to_string().to_uppercase(),
    ]
}

/// Writes today's date into all four texts.
fn refresh(ctx: &mut Context<'_, HomeItem>, texts: &[Handle<Text>; 4]) {
    for (&t, string) in texts.iter().zip(now_strings()) {
        if let Some(mut t) = ctx.at(t) {
            t.set_text(string);
        }
    }
}

impl ItemContent for DailyCalendar {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        // No position, no size, no insets on the root: HomeItem assigns the
        // outer box after this returns. Unpainted, so any area the square
        // core doesn't use stays empty.
        let root = s.spawn(parent, div().style(LayoutStyle::default().center()));
        *s.component_mut::<Paint>(root).unwrap() = Paint::None;

        let core = s.spawn(root, div().style(core_style()));
        let card = s.color(CARD_COLOR);
        *s.component_mut::<Paint>(core).unwrap() = Paint::Quad(Quad::new(card));

        let top_row = s.spawn(core, div().style(top_row_style()));

        let strings = now_strings();
        let texts = Line::ALL.map(|line| {
            let parent = match line {
                Line::Month | Line::Year => top_row.id(),
                Line::Day | Line::Weekday => core.id(),
            };
            s.spawn(
                parent,
                text(&strings[line as usize])
                    .variant(TextVariant::LabelMedium)
                    .size(line.size())
                    .weight(FontWeight::Regular)
                    .color(line.color())
                    .max_lines(1)
                    // Trim to cap height so the gaps are measured glyph to glyph.
                    .vertical_trim(VerticalTrim::CapHeight),
            )
        });

        // One timer for all four texts, re-armed at every local midnight.
        // The app needs RingModule and TimerModule installed.
        s.set_timeout(ClockInterval::Day.until_next(), move |ctx, e| {
            refresh(ctx, &texts);
            ctx.start_timer_for(e.id, ClockInterval::Day.until_next());
        });

        // Layout scales the card; the fonts follow the core's width. Text
        // size never feeds back into the core's size, so this can't loop.
        s.on::<OnChanged<ComputedLayout>>(core, move |ctx, _| {
            let Some(width) = ctx
                .at(core)
                .and_then(|c| c.component::<ComputedLayout>().map(|l| l.rect.width()))
            else {
                return;
            };
            let scale = width / DESIGN;
            if scale > 0.0 && scale.is_finite() {
                for (line, &t) in Line::ALL.iter().zip(&texts) {
                    if let Some(mut t) = ctx.at(t) {
                        t.set_size(line.size() * scale);
                    }
                }
            }
        });

        root
    }
}
