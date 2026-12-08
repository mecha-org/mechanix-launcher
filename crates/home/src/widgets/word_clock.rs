//! A word clock [`ItemContent`]: the time spelled out on two lines, a dot
//! in the top corner, and the day, month and year along the bottom.
//!
//! Same contract as [`DigitalClock`](super::DigitalClock): `HomeItem` owns
//! the root's OUTER box, this widget owns its internals. The root is
//! unpainted and fills the item; the *core* (the card) is kept at the same
//! fixed 2:1 ratio as the digital clock with `aspect_ratio`, centred, and
//! scaled to the largest size that fits. Any leftover area stays empty.
//!
//! The core is a padded column: the words sit on the top padding, the date
//! row on the bottom padding, and `SpaceBetween` keeps them there. Padding
//! is a percentage of the design, so layout alone scales it. Only font
//! sizes can't be percentages: they follow the core's computed width, and
//! so do the two margins that depend on font metrics (see [`balance`]).
//!
//! The date row uses the calendars' label size, so it matches the small
//! text in `DailyCalendar` and `MonthlyCalendar` at every scale.
//!
//! Colours come from theme roles so they stay in step with the launcher.

use chrono::{Local, NaiveTime, Timelike};
use mecha_wayland::mechanix_widgets::prelude::{
    ClockInterval, Text, TextContextExt, TextVariant, text,
};
use mecha_wayland::prelude::Line as FontLine;
use mecha_wayland::prelude::*;

use crate::items::HomeItem;
use crate::items::content::ItemContent;

/// Design size of the core, in design pixels (2:1), as `DigitalClock`.
const DESIGN_W: f32 = 179.0;
const DESIGN_H: f32 = 86.0;
/// Padding between the card's edges and its content.
const PADDING: f32 = 8.0;
/// Diameter of the corner dot.
const DOT: f32 = 4.0;
/// Font size of the spelled-out time.
const WORD_SIZE: f32 = 20.0;
/// Distance from one line of words to the next, cap top to cap top.
const WORD_PITCH: f32 = 22.0;
/// Font size of the date row: the calendars' label size.
const LABEL_SIZE: f32 = 12.0;

const CARD_COLOR: ColorRole = ColorRole::SurfaceContainer;
const WORD_COLOR: ColorRole = ColorRole::OnSurface;
const DOT_COLOR: ColorRole = ColorRole::Primary;
const LABEL_COLOR: ColorRole = ColorRole::OnSurfaceVariant;

/// A word clock card: local time, live, in words, with today's date.
pub struct WordClock;

/// `part` of the design's width, as a percentage. Padding and margin
/// percentages resolve against the width, so this serves both axes.
fn pct(part: f32) -> Val {
    percent(part / DESIGN_W * 100.0)
}

/// As wide as the root allows, never taller than it, always 2:1.
fn core_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .justify(Justify::SpaceBetween)
        .padding_all(pct(PADDING))
        .width(percent(100.0))
        .max_height(percent(100.0))
        .aspect_ratio(DESIGN_W / DESIGN_H)
        .shrink(0.0)
}

/// The words on the left, the dot in the top-right corner.
fn top_row_style() -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .justify(Justify::SpaceBetween)
        .align_items(Align::Start)
}

fn words_style() -> LayoutStyle {
    LayoutStyle::default().column().align_items(Align::Start)
}

fn dot_style() -> LayoutStyle {
    LayoutStyle::default()
        .width(pct(DOT))
        .aspect_ratio(1.0)
        .shrink(0.0)
}

/// Day on the left, month in between, year on the right.
fn date_row_style() -> LayoutStyle {
    LayoutStyle::default().row().justify(Justify::SpaceBetween)
}

const ONES: [&str; 20] = [
    "",
    "ONE",
    "TWO",
    "THREE",
    "FOUR",
    "FIVE",
    "SIX",
    "SEVEN",
    "EIGHT",
    "NINE",
    "TEN",
    "ELEVEN",
    "TWELVE",
    "THIRTEEN",
    "FOURTEEN",
    "FIFTEEN",
    "SIXTEEN",
    "SEVENTEEN",
    "EIGHTEEN",
    "NINETEEN",
];
const TENS: [&str; 6] = ["", "", "TWENTY", "THIRTY", "FORTY", "FIFTY"];

/// `time` in words on two lines: the hour on a 12-hour dial, then the
/// minutes, e.g. `NINE` / `FORTY ONE`, `TEN` / `OH FIVE` or
/// `TWELVE` / `O'CLOCK`.
fn time_words(time: NaiveTime) -> [String; 2] {
    let hour = match time.hour() % 12 {
        0 => 12,
        h => h,
    };
    let minute = time.minute() as usize;
    let minutes = match minute {
        0 => "O'CLOCK".to_string(),
        1..=9 => format!("OH {}", ONES[minute]),
        10..=19 => ONES[minute].to_string(),
        _ if minute.is_multiple_of(10) => TENS[minute / 10].to_string(),
        _ => format!("{} {}", TENS[minute / 10], ONES[minute % 10]),
    };
    [ONES[hour as usize].to_string(), minutes]
}

/// Which text a handle is, so a resize knows its design font size.
#[derive(Clone, Copy)]
enum Line {
    Hour,
    Minute,
    Day,
    Month,
    Year,
}

impl Line {
    const ALL: [Line; 5] = [Line::Hour, Line::Minute, Line::Day, Line::Month, Line::Year];

    fn size(self) -> f32 {
        match self {
            Line::Hour | Line::Minute => WORD_SIZE,
            _ => LABEL_SIZE,
        }
    }

    fn color(self) -> ColorRole {
        match self {
            Line::Hour | Line::Minute => WORD_COLOR,
            _ => LABEL_COLOR,
        }
    }

    fn variant(self) -> TextVariant {
        match self {
            Line::Hour | Line::Minute => TextVariant::HeadlineMedium,
            _ => TextVariant::LabelMedium,
        }
    }
}

/// The current time and date, in [`Line::ALL`] order.
fn now_strings() -> [String; 5] {
    let now = Local::now();
    let [hour, minute] = time_words(now.time());
    [
        hour,
        minute,
        now.format("%d").to_string(),
        now.format("%b").to_string().to_uppercase(),
        now.format("%Y").to_string(),
    ]
}

/// Writes the current time and date into all five texts.
fn refresh(ctx: &mut Context<'_, HomeItem>, texts: &[Handle<Text>; 5]) {
    for (&t, string) in texts.iter().zip(now_strings()) {
        if let Some(mut t) = ctx.at(t) {
            t.set_text(string);
        }
    }
}

/// `t`'s line metrics at its current font size.
fn line_of(ctx: &mut Context<'_, HomeItem>, t: Handle<Text>) -> Option<FontLine> {
    let native = ctx.at(t).map(|mut t| t.me().native())?;
    let (font, size) = ctx.at(native).map(|mut t| (t.me().font, t.me().px))?;
    Some(ctx.resource::<Atlas>().line(font, size))
}

/// The handles [`balance`] sets margins on.
#[derive(Clone, Copy)]
struct Balanced {
    hour: Handle<Text>,
    minute: Handle<Text>,
    day: Handle<Text>,
    dot: Handle<Div>,
    top_row: Handle<Div>,
    date_row: Handle<Div>,
}

/// Sets the margins that depend on font metrics, so the visible gap from
/// the card's edge to the glyphs is the same on all four sides.
///
/// A text box is a full line, so the caps sit below its top by the space
/// the font reserves above them, and the baseline sits above its bottom by
/// the descent. In this font the two are equal (see `MonthlyCalendar`'s
/// `balance_bottom`), so each text carries a slack of its own descent.
///
/// The bottom gap is the padding plus the date row's slack; that is the
/// gap every side gets:
/// - left and right: both rows are inset by the date row's slack;
/// - top: the words carry a larger slack, so the top row is pulled up by
///   the difference;
/// - the dot has no text to bring slack along, so it is pushed down by the
///   words' slack and its top lines up with the caps.
///
/// Two stacked lines are also a full line height apart, more than the
/// design's pitch, so the minute line gets a negative top margin that
/// brings it to [`WORD_PITCH`].
///
/// FIXME: `VerticalTrim::CapHeight` is stored but never applied by
/// mecha-wayland's text layout, so text boxes keep their full line height.
/// Once it trims to cap height, the slack is gone: every margin here but
/// the minute line's becomes zero, and that one becomes `WORD_PITCH` minus
/// the cap height.
fn balance(ctx: &mut Context<'_, HomeItem>, nodes: &Balanced, scale: f32) {
    let (Some(words), Some(label)) = (line_of(ctx, nodes.hour), line_of(ctx, nodes.day)) else {
        return;
    };
    let words_slack = -words.descent;
    let label_slack = -label.descent;
    let zero = px(0.0);

    if let Some(mut r) = ctx.at(nodes.top_row) {
        let top = label_slack - words_slack;
        r.set_margin(Insets::new(px(top), px(label_slack), zero, px(label_slack)));
    }
    if let Some(mut r) = ctx.at(nodes.date_row) {
        r.set_margin(Insets::new(zero, px(label_slack), zero, px(label_slack)));
    }
    if let Some(mut d) = ctx.at(nodes.dot) {
        d.set_margin(Insets::new(px(words_slack), zero, zero, zero));
    }
    if let Some(mut m) = ctx.at(nodes.minute) {
        let height = words.ascent - words.descent + words.gap;
        m.set_margin(Insets::new(
            px(WORD_PITCH * scale - height),
            zero,
            zero,
            zero,
        ));
    }
}

/// Keeps the dot a circle: the renderer doesn't clamp corner radii, so the
/// radius follows the dot's scaled size.
fn round_dot(ctx: &mut Context<'_, HomeItem>, dot: Handle<Div>, scale: f32) {
    if let Some(mut d) = ctx.at(dot)
        && let Some(Paint::Quad(quad)) = d.component_mut::<Paint>().as_deref_mut()
    {
        quad.radii = Corners::all(DOT * scale / 2.0);
    }
}

impl ItemContent for WordClock {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        // No position, no size, no insets on the root: HomeItem assigns the
        // outer box after this returns. Unpainted, so any area the 2:1 core
        // doesn't use stays empty.
        let root = s.spawn(parent, div().style(LayoutStyle::default().center()));
        *s.component_mut::<Paint>(root).unwrap() = Paint::None;

        let core = s.spawn(root, div().style(core_style()));
        let card = s.color(CARD_COLOR);
        *s.component_mut::<Paint>(core).unwrap() = Paint::Quad(Quad::new(card));

        let top_row = s.spawn(core, div().style(top_row_style()));
        let words = s.spawn(top_row, div().style(words_style()));
        let dot = s.spawn(top_row, div().style(dot_style()));
        let dot_color = s.color(DOT_COLOR);
        *s.component_mut::<Paint>(dot).unwrap() =
            Paint::Quad(Quad::new(dot_color).radius(DOT / 2.0));
        let date_row = s.spawn(core, div().style(date_row_style()));

        let strings = now_strings();
        let texts = Line::ALL.map(|line| {
            let parent = match line {
                Line::Hour | Line::Minute => words.id(),
                Line::Day | Line::Month | Line::Year => date_row.id(),
            };
            s.spawn(
                parent,
                text(&strings[line as usize])
                    .variant(line.variant())
                    .size(line.size())
                    .weight(FontWeight::Regular)
                    .color(line.color())
                    .max_lines(1)
                    // Trim to cap height so the padding is glyph to edge.
                    .vertical_trim(VerticalTrim::CapHeight),
            )
        });
        let [hour, minute, day, ..] = texts;
        let balanced = Balanced {
            hour,
            minute,
            day,
            dot,
            top_row,
            date_row,
        };

        // One timer for all five texts, re-armed at every wall-clock minute
        // boundary; the date rolls over with the first minute of the day.
        // The app needs RingModule and TimerModule installed.
        s.set_timeout(ClockInterval::Minute.until_next(), move |ctx, e| {
            refresh(ctx, &texts);
            ctx.start_timer_for(e.id, ClockInterval::Minute.until_next());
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
            let scale = width / DESIGN_W;
            if !(scale > 0.0 && scale.is_finite()) {
                return;
            }
            for (line, &t) in Line::ALL.iter().zip(&texts) {
                if let Some(mut t) = ctx.at(t) {
                    t.set_size(line.size() * scale);
                }
            }
            balance(ctx, &balanced, scale);
            round_dot(ctx, dot, scale);
        });

        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(h: u32, m: u32) -> [String; 2] {
        time_words(NaiveTime::from_hms_opt(h, m, 0).unwrap())
    }

    #[test]
    fn matches_the_design() {
        assert_eq!(words(21, 41), ["NINE", "FORTY ONE"]);
    }

    #[test]
    fn hours_use_a_twelve_hour_dial() {
        assert_eq!(words(0, 15)[0], "TWELVE");
        assert_eq!(words(12, 15)[0], "TWELVE");
        assert_eq!(words(13, 15)[0], "ONE");
        assert_eq!(words(23, 15)[0], "ELEVEN");
    }

    #[test]
    fn minutes_read_naturally() {
        assert_eq!(words(9, 0)[1], "O'CLOCK");
        assert_eq!(words(9, 5)[1], "OH FIVE");
        assert_eq!(words(9, 10)[1], "TEN");
        assert_eq!(words(9, 17)[1], "SEVENTEEN");
        assert_eq!(words(9, 30)[1], "THIRTY");
        assert_eq!(words(9, 59)[1], "FIFTY NINE");
    }
}
