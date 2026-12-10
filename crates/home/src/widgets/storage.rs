//! A storage [`ItemContent`]: used / total along the top, a grid of blocks
//! in the middle, one block per share of the disk, and the `STORAGE` label
//! underneath.
//!
//! `HomeItem` owns the root's OUTER box, this widget owns its internals. The
//! root is unpainted and fills the item; the *core* (the card) is kept
//! square with `aspect_ratio`, centred, and scaled to the largest size that
//! fits.
//!
//! The core is a padded column of header, grid and label. The header sits on
//! the top padding, the label on the bottom padding, and `SpaceBetween`
//! puts the grid exactly between them, so both gaps are equal. Texts are
//! trimmed to cap height, so the padding alone is the gap from the card's
//! edge to the content on all four sides. The grid stretches across the
//! content box, so it sits the same distance from the left and right edges.
//!
//! Blocks are wider than tall and fill from the bottom left: left to right
//! along the bottom row, then the row above. Used blocks are light, the
//! last used one is the primary colour, and free blocks are dark.
//!
//! All geometry is in percentages of the design, so layout alone scales it.
//! The gap between rows is a top padding rather than a `row_gap`, since
//! padding percentages resolve against the parent's width. Only font sizes
//! can't be percentages: they follow the core's computed width.
//!
//! The numbers come from [`DiskUsage`]: read once when the card comes on
//! screen, then once a minute. Until the first reading the label shows
//! `--GB` over an empty grid. An update rewrites the label only if its
//! text changed and repaints only the blocks whose state changed, so a
//! minute with no visible change costs no layout and no paint.
//!
//! Colours come from theme roles so they stay in step with the launcher.

use mecha_wayland::mechanix_widgets::prelude::{
    Text, TextBuilder, TextContextExt, TextVariant, text,
};
use mecha_wayland::prelude::*;

use crate::items::HomeItem;
use crate::items::content::ItemContent;
use crate::stats::{DiskUsage, WatchStats};

/// Design size of the (square) core, in design pixels.
const DESIGN: f32 = 88.0;
/// Padding between the card's edges and its content.
const PADDING: f32 = 8.0;
/// One block, and the gaps between blocks across and down.
const CELL_W: f32 = 11.0;
const CELL_H: f32 = 8.0;
const COLUMN_GAP: f32 = 4.0;
const ROW_GAP: f32 = 3.0;
const COLUMNS: usize = 5;
const ROWS: usize = 3;
const CELLS: usize = COLUMNS * ROWS;
/// Width of the grid in the design: five blocks and four gaps. Blocks and
/// gaps are shares of it; the grid itself stretches to the content box.
const GRID_W: f32 = COLUMNS as f32 * CELL_W + (COLUMNS - 1) as f32 * COLUMN_GAP;
/// Font size that gives the design's cap height.
const LABEL_SIZE: f32 = 12.0;

const CARD_COLOR: ColorRole = ColorRole::SurfaceContainerLow;
const USAGE_COLOR: ColorRole = ColorRole::OnSurface;
const TITLE_COLOR: ColorRole = ColorRole::OnSecondaryFixed;
const USED_COLOR: ColorRole = ColorRole::OnSecondaryFixedVariant;
const LAST_USED_COLOR: ColorRole = ColorRole::Primary;
const FREE_COLOR: ColorRole = ColorRole::SurfaceContainerHigh;

const GB: u64 = 1_000_000_000;

/// The label before the first reading.
/// Widest label that fits the heading without clipping.
const MAX_LABEL_CHARS: usize = 10;

const UNKNOWN: &str = "--GB";

/// How full a disk is, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Usage {
    used: u64,
    total: u64,
}

impl From<DiskUsage> for Usage {
    fn from(disk: DiskUsage) -> Self {
        Usage {
            used: disk.used,
            total: disk.total,
        }
    }
}

impl Usage {
    /// Nothing known: every block free.
    const EMPTY: Usage = Usage { used: 0, total: 0 };

    /// `used/totalGB` in decimal gigabytes, one decimal, a trailing `.0`
    /// dropped. If that would be wider than `MAX_LABEL_CHARS` (it would clip
    /// the trailing `GB`), both numbers are rounded to whole gigabytes.
    fn label(self) -> String {
        let label = format!("{}/{}GB", gb(self.used), gb(self.total));
        if label.len() <= MAX_LABEL_CHARS {
            return label;
        }
        let whole = |b: u64| (b as f64 / GB as f64).round() as u64;
        format!("{}/{}GB", whole(self.used), whole(self.total))
    }

    /// What each block shows, in fill order (bottom left first). Any use at
    /// all lights at least one block, and a full disk lights them all.
    fn cells(self) -> [Cell; CELLS] {
        let filled = if self.total == 0 {
            0
        } else {
            let share = self.used.min(self.total) as f64 / self.total as f64;
            let n = (share * CELLS as f64).round() as usize;
            if self.used > 0 { n.max(1) } else { 0 }
        };
        std::array::from_fn(|i| match (i + 1).cmp(&filled) {
            std::cmp::Ordering::Less => Cell::Used,
            std::cmp::Ordering::Equal => Cell::LastUsed,
            std::cmp::Ordering::Greater => Cell::Free,
        })
    }
}

/// Bytes as decimal gigabytes, one decimal, a trailing `.0` dropped.
fn gb(bytes: u64) -> String {
    let s = format!("{:.1}", bytes as f64 / GB as f64);
    s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
}

/// Fill-order index of the block at `row` (0 is the top) and `column`.
fn fill_index(row: usize, column: usize) -> usize {
    (ROWS - 1 - row) * COLUMNS + column
}

/// What one block of the grid shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Used,
    LastUsed,
    Free,
}

impl Cell {
    fn color(self) -> ColorRole {
        match self {
            Cell::Used => USED_COLOR,
            Cell::LastUsed => LAST_USED_COLOR,
            Cell::Free => FREE_COLOR,
        }
    }
}

/// A storage card: how much of the disk is used.
pub struct Storage;

/// The nodes that change with the value, and what they show now.
struct Grid {
    label: Handle<Text>,
    label_text: String,
    /// Fill order, bottom left first, like [`Usage::cells`].
    blocks: [Handle<Div>; CELLS],
    cells: [Cell; CELLS],
    /// Each [`Cell`]'s colour, in declaration order, resolved at build.
    colors: [Color; 3],
}

impl Grid {
    /// Writes `usage` into the card, touching only what differs from what
    /// it shows.
    fn show(&mut self, ctx: &mut Context<'_, HomeItem>, usage: Usage) {
        let label = usage.label();
        if label != self.label_text
            && let Some(mut t) = ctx.at(self.label)
        {
            t.set_text(label.clone());
            self.label_text = label;
        }
        for ((&block, shown), cell) in self.blocks.iter().zip(&mut self.cells).zip(usage.cells()) {
            if *shown == cell {
                continue;
            }
            *shown = cell;
            let color = self.colors[cell as usize];
            if let Some(mut node) = ctx.at(block)
                && let Some(mut paint) = node.component_mut::<Paint>()
            {
                *paint = Paint::Quad(Quad::new(color));
            }
        }
    }
}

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

/// No width: the core's column stretches it across the content box.
fn grid_style() -> LayoutStyle {
    LayoutStyle::default().column().shrink(0.0)
}

/// A row of blocks. Every row but the first is pushed down by one gap.
fn row_style(first: bool) -> LayoutStyle {
    let top = if first { px(0.0) } else { pct(ROW_GAP, GRID_W) };
    LayoutStyle::default()
        .row()
        .column_gap(pct(COLUMN_GAP, GRID_W))
        .width(percent(100.0))
        .padding(Insets::new(top, px(0.0), px(0.0), px(0.0)))
        .shrink(0.0)
}

fn cell_style() -> LayoutStyle {
    LayoutStyle::default()
        .width(pct(CELL_W, GRID_W))
        .aspect_ratio(CELL_W / CELL_H)
        .shrink(0.0)
}

fn label_text(string: &str, color: ColorRole) -> TextBuilder {
    text(string)
        .variant(TextVariant::LabelMedium)
        .size(LABEL_SIZE)
        .weight(FontWeight::Regular)
        .color(color)
        .max_lines(1)
        // Trim to cap height so the padding is glyph to edge.
        .vertical_trim(VerticalTrim::CapHeight)
}

impl ItemContent for Storage {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        // No position, no size, no insets on the root: HomeItem assigns the
        // outer box after this returns. Unpainted, so any area the square
        // core doesn't use stays empty.
        let root = s.spawn(parent, div().style(LayoutStyle::default().center()));
        *s.component_mut::<Paint>(root).unwrap() = Paint::None;

        let core = s.spawn(root, div().style(core_style()));
        let card = s.color(CARD_COLOR);
        *s.component_mut::<Paint>(core).unwrap() = Paint::Quad(Quad::new(card));

        let label: Handle<Text> = s.spawn(core, label_text(UNKNOWN, USAGE_COLOR));

        let colors = [Cell::Used, Cell::LastUsed, Cell::Free].map(|cell| s.color(cell.color()));
        let cells = Usage::EMPTY.cells();
        // Spawned top row first, as they're laid out; kept in fill order.
        let mut blocks = [None; CELLS];
        let grid = s.spawn(core, div().style(grid_style()));
        for row in 0..ROWS {
            let row_div = s.spawn(grid, div().style(row_style(row == 0)));
            for column in 0..COLUMNS {
                let index = fill_index(row, column);
                let handle = s.spawn(row_div, div().style(cell_style()));
                let color = colors[cells[index] as usize];
                *s.component_mut::<Paint>(handle).unwrap() = Paint::Quad(Quad::new(color));
                blocks[index] = Some(handle);
            }
        }
        let blocks = blocks.map(|b| b.expect("every block is spawned"));

        // Centred under the grid; the column would otherwise stretch it left.
        let title: Handle<Text> = s.spawn(core, label_text("STORAGE", TITLE_COLOR));
        if let Some(mut style) = s.component_mut::<LayoutStyle>(title) {
            *style = style.clone().align_self(Align::Center);
        }

        // Layout scales the card; the fonts follow the core's width. Text
        // size never feeds back into the core's size, so this can't loop.
        s.on::<OnChanged<ComputedLayout>>(core, move |ctx, _| {
            let Some(width) = ctx
                .at(core)
                .and_then(|c| c.component::<ComputedLayout>().map(|l| l.rect.width()))
            else {
                return;
            };
            let size = LABEL_SIZE * width / DESIGN;
            if !(size > 0.0 && size.is_finite()) {
                return;
            }
            for t in [label, title] {
                if let Some(mut t) = ctx.at(t) {
                    t.set_size(size);
                }
            }
        });

        let mut nodes = Grid {
            label,
            label_text: UNKNOWN.to_owned(),
            blocks,
            cells,
            colors,
        };
        s.watch(root, move |ctx, disk: &DiskUsage| {
            nodes.show(ctx, Usage::from(*disk));
        });

        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_trims_whole_gigabytes() {
        let usage = Usage {
            used: 5_500_000_000,
            total: 16 * GB,
        };
        assert_eq!(usage.label(), "5.5/16GB");
    }

    #[test]
    fn label_drops_decimals_when_wide() {
        let usage = Usage {
            used: 148_400_000_000,
            total: 157_700_000_000,
        };
        assert_eq!(usage.label(), "148/158GB");
    }

    #[test]
    fn cells_fill_in_order() {
        // A third of the blocks: all but the last used, then the highlight.
        let usage = Usage { used: 1, total: 3 };
        let filled = CELLS / 3;
        let cells = usage.cells();
        assert!(cells[..filled - 1].iter().all(|&c| c == Cell::Used));
        assert_eq!(cells[filled - 1], Cell::LastUsed);
        assert!(cells[filled..].iter().all(|&c| c == Cell::Free));
    }

    #[test]
    fn fill_starts_bottom_left() {
        assert_eq!(fill_index(ROWS - 1, 0), 0);
        assert_eq!(fill_index(ROWS - 1, COLUMNS - 1), COLUMNS - 1);
        assert_eq!(fill_index(ROWS - 2, 0), COLUMNS);
        assert_eq!(fill_index(0, COLUMNS - 1), CELLS - 1);
    }

    #[test]
    fn edge_cases() {
        let empty = Usage { used: 0, total: GB };
        assert!(empty.cells().iter().all(|&c| c == Cell::Free));
        let tiny = Usage { used: 1, total: GB };
        assert_eq!(tiny.cells()[0], Cell::LastUsed);
        let full = Usage {
            used: GB,
            total: GB,
        };
        assert_eq!(full.cells()[CELLS - 1], Cell::LastUsed);
        let none = Usage { used: 0, total: 0 };
        assert!(none.cells().iter().all(|&c| c == Cell::Free));
    }
}
