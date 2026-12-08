//! A monthly calendar [`ItemContent`]: the month and today's day along the
//! top, and a dot grid of the whole month underneath, one square per day.
//!
//! Same contract as [`DailyCalendar`](super::DailyCalendar): `HomeItem` owns
//! the root's OUTER box, this widget owns its internals. The root is
//! unpainted and fills the item; the *core* (the card) is kept square with
//! `aspect_ratio`, centred, and scaled to the largest size that fits.
//!
//! The grid has seven columns, Sunday first, and up to six week rows. Days
//! before the first of the month are blank, days already gone are lighter,
//! today is the primary colour and the days still to come are darker. Week
//! rows the month doesn't reach are hidden, and the core's `SpaceBetween`
//! keeps the grid on the bottom padding whatever its height. The grid
//! stretches across the content box, so its squares and gaps scale with
//! it and it sits the same distance from the left and right edges.
//!
//! All geometry is in percentages of the design, so layout alone scales it.
//! Padding percentages resolve against the parent's width, which is why the
//! gap between week rows is a top padding rather than a `row_gap` (that
//! would resolve against the grid's auto height). Only font sizes can't be
//! percentages: they follow the core's computed width, and so do the
//! margins that match the header's font metrics, which make the gap from
//! the card's edge to the content the same on all four sides (see
//! [`balance`]).
//!
//! Colours come from theme roles so they stay in step with the launcher.

use chrono::{Datelike, Local, NaiveDate};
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
/// Side of one day square, and the gap between squares.
const CELL: f32 = 6.0;
const GAP: f32 = 4.0;
const COLUMNS: usize = 7;
const ROWS: usize = 6;
/// Width of the grid in the design: seven squares and six gaps. Squares
/// and gaps are shares of it; the grid itself stretches to the content box
/// less its side margins (see [`balance`]).
const GRID_W: f32 = COLUMNS as f32 * CELL + (COLUMNS - 1) as f32 * GAP;
/// Font size that gives the design's cap height.
const LABEL_SIZE: f32 = 12.0;

const CARD_COLOR: ColorRole = ColorRole::SurfaceContainer;
const MONTH_COLOR: ColorRole = ColorRole::OnSurfaceVariant;
const DAY_COLOR: ColorRole = ColorRole::Primary;
const PAST_COLOR: ColorRole = ColorRole::SurfaceContainerHighest;
const TODAY_COLOR: ColorRole = ColorRole::Primary;
const FUTURE_COLOR: ColorRole = ColorRole::SurfaceContainerHigh;

/// A monthly calendar card: this month's days, live, rolling over at local
/// midnight.
pub struct MonthlyCalendar;

/// `part` of `whole`, as a percentage.
fn pct(part: f32, whole: f32) -> Val {
    percent(part / whole * 100.0)
}

/// As wide as the root allows, never taller than it, always 1:1. Padding
/// percentages resolve against the width, which equals the height here.
fn core_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .justify(Justify::SpaceBetween)
        .padding_all(pct(PADDING, DESIGN))
        .width(percent(100.0))
        .max_height(percent(100.0))
        .aspect_ratio(1.0)
        .shrink(0.0)
}

/// Month on the left, today's day on the right.
fn header_style() -> LayoutStyle {
    LayoutStyle::default().row().justify(Justify::SpaceBetween)
}

/// No width: the core's column stretches it across the content box, less
/// the side margins [`balance`] sets.
fn grid_style() -> LayoutStyle {
    LayoutStyle::default().column().shrink(0.0)
}

/// A week. Every week but the first is pushed down by one gap.
fn week_style(first: bool) -> LayoutStyle {
    let top = if first { px(0.0) } else { pct(GAP, GRID_W) };
    LayoutStyle::default()
        .row()
        .column_gap(pct(GAP, GRID_W))
        .width(percent(100.0))
        .padding(Insets::new(top, px(0.0), px(0.0), px(0.0)))
        .shrink(0.0)
}

fn cell_style() -> LayoutStyle {
    LayoutStyle::default()
        .width(pct(CELL, GRID_W))
        .aspect_ratio(1.0)
        .shrink(0.0)
}

/// What one square of the grid shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    /// Outside the month.
    Blank,
    Past,
    Today,
    Future,
}

impl Cell {
    fn color(self) -> Option<ColorRole> {
        match self {
            Cell::Blank => None,
            Cell::Past => Some(PAST_COLOR),
            Cell::Today => Some(TODAY_COLOR),
            Cell::Future => Some(FUTURE_COLOR),
        }
    }
}

/// Today's month as a grid: what each square shows, and how many week rows
/// the month needs.
struct Month {
    label: String,
    day: String,
    cells: [[Cell; COLUMNS]; ROWS],
    weeks: usize,
}

impl Month {
    fn today() -> Self {
        Self::of(Local::now().date_naive())
    }

    fn of(today: NaiveDate) -> Self {
        let first = today.with_day(1).expect("every month has a first day");
        let next = first
            .checked_add_months(chrono::Months::new(1))
            .expect("date within chrono's range");
        let days = (next - first).num_days() as usize;
        let offset = first.weekday().num_days_from_sunday() as usize;
        let today_day = today.day() as usize;

        let cells = std::array::from_fn(|row| {
            std::array::from_fn(|column| {
                let index = row * COLUMNS + column;
                match (index + 1).checked_sub(offset) {
                    Some(day) if (1..=days).contains(&day) => match day.cmp(&today_day) {
                        std::cmp::Ordering::Less => Cell::Past,
                        std::cmp::Ordering::Equal => Cell::Today,
                        std::cmp::Ordering::Greater => Cell::Future,
                    },
                    _ => Cell::Blank,
                }
            })
        });

        Self {
            label: today.format("%b").to_string().to_uppercase(),
            day: today.format("%d").to_string(),
            cells,
            weeks: (offset + days).div_ceil(COLUMNS),
        }
    }
}

/// The paint a square shows in `cell`'s state.
fn cell_paint(color: Option<Color>) -> Paint {
    match color {
        Some(color) => Paint::Quad(Quad::new(color)),
        None => Paint::None,
    }
}

/// The nodes `refresh` rewrites.
#[derive(Clone, Copy)]
struct Nodes {
    label: Handle<Text>,
    day: Handle<Text>,
    weeks: [Handle<Div>; ROWS],
    cells: [[Handle<Div>; COLUMNS]; ROWS],
}

/// Writes today's month into the header and the grid.
fn refresh(ctx: &mut Context<'_, HomeItem>, nodes: &Nodes) {
    let month = Month::today();

    for (handle, string) in [(nodes.label, month.label), (nodes.day, month.day)] {
        if let Some(mut t) = ctx.at(handle) {
            t.set_text(string);
        }
    }

    for (row, &week) in nodes.weeks.iter().enumerate() {
        if let Some(mut w) = ctx.at(week) {
            let display = if row < month.weeks {
                Display::Flex
            } else {
                Display::Hidden
            };
            w.set_display(display);
        }
    }

    for (handles, cells) in nodes.cells.iter().zip(&month.cells) {
        for (&handle, cell) in handles.iter().zip(cells) {
            let color = cell.color().map(|role| ctx.color(role));
            if let Some(mut c) = ctx.at(handle)
                && let Some(mut paint) = c.component_mut::<Paint>()
            {
                *paint = cell_paint(color);
            }
        }
    }
}

/// Sets the margins that depend on the header's font metrics, so the gap
/// from the card's edge to the content is the same on all four sides.
///
/// A text box is a full line, so the header's caps sit below the top
/// padding by the space the font reserves above them. In this font that
/// space equals the descent, which is what keeps `DailyCalendar` balanced:
/// its top line's slack above the caps matches its bottom line's descent.
/// The top gap is therefore the padding plus the descent, and every other
/// side gets the same:
/// - bottom: the grid has no text to bring slack along, so it is lifted
///   off the bottom padding by the descent;
/// - left and right: the header and the grid are both inset by the
///   descent, and the grid stretches between those insets.
///
/// FIXME: `VerticalTrim::CapHeight` is stored but never applied by
/// mecha-wayland's text layout, so text boxes keep their
/// full line height. Once it trims to cap height, the header's slack is
/// gone: remove this function and its call, and the padding alone is the
/// gap on every side.
fn balance(
    ctx: &mut Context<'_, HomeItem>,
    label: Handle<Text>,
    header: Handle<Div>,
    grid: Handle<Div>,
) {
    let Some(native) = ctx.at(label).map(|mut t| t.me().native()) else {
        return;
    };
    let Some((font, size)) = ctx.at(native).map(|mut t| (t.me().font, t.me().px)) else {
        return;
    };
    let descent = px(-ctx.resource::<Atlas>().line(font, size).descent);
    let zero = px(0.0);
    if let Some(mut h) = ctx.at(header) {
        h.set_margin(Insets::new(zero, descent, zero, descent));
    }
    if let Some(mut g) = ctx.at(grid) {
        g.set_margin(Insets::new(zero, descent, descent, descent));
    }
}

impl ItemContent for MonthlyCalendar {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        // No position, no size, no insets on the root: HomeItem assigns the
        // outer box after this returns. Unpainted, so any area the square
        // core doesn't use stays empty.
        let root = s.spawn(parent, div().style(LayoutStyle::default().center()));
        *s.component_mut::<Paint>(root).unwrap() = Paint::None;

        let core = s.spawn(root, div().style(core_style()));
        let card = s.color(CARD_COLOR);
        *s.component_mut::<Paint>(core).unwrap() = Paint::Quad(Quad::new(card));

        let month = Month::today();

        let header = s.spawn(core, div().style(header_style()));
        let [label, day] =
            [(&month.label, MONTH_COLOR), (&month.day, DAY_COLOR)].map(|(string, color)| {
                s.spawn(
                    header,
                    text(string)
                        .variant(TextVariant::LabelMedium)
                        .size(LABEL_SIZE)
                        .weight(FontWeight::Regular)
                        .color(color)
                        .max_lines(1)
                        // Trim to cap height so the padding is glyph to edge.
                        .vertical_trim(VerticalTrim::CapHeight),
                )
            });

        let grid = s.spawn(core, div().style(grid_style()));
        let mut weeks = Vec::with_capacity(ROWS);
        let mut cells = Vec::with_capacity(ROWS);
        for (row, states) in month.cells.iter().enumerate() {
            let mut style = week_style(row == 0);
            if row >= month.weeks {
                style = style.display(Display::Hidden);
            }
            let week = s.spawn(grid, div().style(style));
            let row_cells = states.map(|cell| {
                let handle = s.spawn(week, div().style(cell_style()));
                let color = cell.color().map(|role| s.color(role));
                *s.component_mut::<Paint>(handle).unwrap() = cell_paint(color);
                handle
            });
            weeks.push(week);
            cells.push(row_cells);
        }
        let nodes = Nodes {
            label,
            day,
            weeks: weeks.try_into().unwrap_or_else(|_| unreachable!()),
            cells: cells.try_into().unwrap_or_else(|_| unreachable!()),
        };

        // One timer for the whole card, re-armed at every local midnight.
        // The app needs RingModule and TimerModule installed.
        s.set_timeout(ClockInterval::Day.until_next(), move |ctx, e| {
            refresh(ctx, &nodes);
            ctx.start_timer_for(e.id, ClockInterval::Day.until_next());
        });

        // Layout scales the card; the font follows the core's width. Text
        // size never feeds back into the core's size, so this can't loop.
        s.on::<OnChanged<ComputedLayout>>(core, move |ctx, _| {
            let Some(width) = ctx
                .at(core)
                .and_then(|c| c.component::<ComputedLayout>().map(|l| l.rect.width()))
            else {
                return;
            };
            let size = LABEL_SIZE * width / DESIGN;
            if size > 0.0 && size.is_finite() {
                for t in [label, day] {
                    if let Some(mut t) = ctx.at(t) {
                        t.set_size(size);
                    }
                }
            }
            balance(ctx, label, header, grid);
        });

        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn september_2025_matches_the_design() {
        let month = Month::of(NaiveDate::from_ymd_opt(2025, 9, 8).unwrap());
        assert_eq!(month.label, "SEP");
        assert_eq!(month.day, "08");
        assert_eq!(month.weeks, 5);
        // 1 Sep 2025 is a Monday: one blank, then six past days.
        assert_eq!(month.cells[0][0], Cell::Blank);
        assert!(month.cells[0][1..].iter().all(|&c| c == Cell::Past));
        assert_eq!(month.cells[1][0], Cell::Past);
        assert_eq!(month.cells[1][1], Cell::Today);
        assert!(month.cells[1][2..].iter().all(|&c| c == Cell::Future));
        // The 30th is a Tuesday; the rest of that week is blank.
        assert_eq!(month.cells[4][2], Cell::Future);
        assert!(month.cells[4][3..].iter().all(|&c| c == Cell::Blank));
        assert!(month.cells[5].iter().all(|&c| c == Cell::Blank));
    }

    #[test]
    fn long_month_needs_six_weeks() {
        // 1 Aug 2026 is a Saturday, and August has 31 days.
        let month = Month::of(NaiveDate::from_ymd_opt(2026, 8, 31).unwrap());
        assert_eq!(month.weeks, 6);
        assert_eq!(month.cells[5][1], Cell::Today);
    }
}
