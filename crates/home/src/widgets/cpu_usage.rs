//! A CPU usage [`ItemContent`]: the load band (`low` … `high`) along the top, the
//! usage percentage as a fuel gauge in the middle, and the `CPU` label
//! underneath.
//!
//! Laid out like the storage widget: `HomeItem` owns the root's outer box,
//! the square core is a padded column whose header and label sit on the
//! padding, with `SpaceBetween` putting the gauge exactly between them.
//! Texts are trimmed to cap height, so the padding is the gap from the
//! card's edge to the content on all four sides.
//!
//! The gauge stretches across the content box. The number is drawn twice:
//! once in grey, in flow, which sizes the gauge; then in the primary colour
//! inside a bottom-anchored, clipped box whose height is the percentage of
//! the gauge's height. A primary line sits on top of that box, so 0% is all
//! grey with the line on the baseline and 100% is all primary with the line
//! over the top of the digits.
//!
//! Colours come from theme roles so they stay in step with the launcher.

use mecha_wayland::mechanix_widgets::prelude::{
    Text, TextBuilder, TextContextExt, TextVariant, text,
};
use std::time::Duration;

use mecha_wayland::prelude::*;

use crate::items::HomeItem;
use crate::items::content::ItemContent;

/// Design size of the (square) core, in design pixels.
const DESIGN: f32 = 88.0;
/// Padding between the card's edges and its content.
const PADDING: f32 = 8.0;
/// Width of the content box, which the gauge and its line span.
const CONTENT_W: f32 = DESIGN - 2.0 * PADDING;
/// Thickness of the gauge line.
const LINE_H: f32 = 1.0;
/// How far the primary number's clip reaches past the gauge's bottom (and,
/// when full, its top), in logical pixels. The digits are trimmed to cap
/// height, but round ones overshoot it and anti-aliasing adds a pixel, so
/// clipping exactly at the edge shaves their last row off.
const BLEED: f32 = 3.0;
/// Font sizes that give the design's cap heights.
const LABEL_SIZE: f32 = 12.0;
const NUMBER_SIZE: f32 = 34.0;

const CARD_COLOR: ColorRole = ColorRole::SurfaceContainerLow;
const BAND_COLOR: ColorRole = ColorRole::OnSurface;
const TITLE_COLOR: ColorRole = ColorRole::OnSecondaryFixed;
const EMPTY_COLOR: ColorRole = ColorRole::OnSecondaryFixedVariant;
const FILL_COLOR: ColorRole = ColorRole::Primary;

/// CPU usage, a whole percentage in `0..=100`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Usage(u8);

impl Usage {
    /// FIXME: hardcoded. The only place the value comes from.
    fn current() -> Self {
        Usage::new(62)
    }

    fn new(percent: u8) -> Self {
        Usage(percent.min(100))
    }

    /// The load band shown along the top, in five equal steps.
    fn band(self) -> &'static str {
        match self.0 {
            0..20 => "low",
            20..40 => "low-med",
            40..60 => "med",
            60..80 => "med-high",
            _ => "high",
        }
    }

    fn label(self) -> String {
        self.0.to_string()
    }

    fn fill(self) -> Val {
        percent(self.0 as f32)
    }
}

/// A CPU card: how busy the processor is.
pub struct CpuUsage;

/// The nodes that change with the value.
// Unused while the debug sweep is off and before live data is wired in.
#[allow(dead_code)]
#[derive(Clone, Copy)]
struct Gauge {
    band: Handle<Text>,
    empty: Handle<Text>,
    full: Handle<Text>,
    fill: Handle<Div>,
    line: Handle<Div>,
}

/// Writes `usage` into the card: the band, both numbers, the fill's height
/// and the line's position.
#[allow(dead_code)]
fn show(ctx: &mut Context<'_, HomeItem>, gauge: Gauge, usage: Usage) {
    if let Some(mut t) = ctx.at(gauge.band) {
        t.set_text(usage.band().to_owned());
    }
    for t in [gauge.empty, gauge.full] {
        if let Some(mut t) = ctx.at(t) {
            t.set_text(usage.label());
        }
    }
    if let Some(mut c) = ctx.at(gauge.fill) {
        c.set_style(fill_style(usage));
    }
    if let Some(mut c) = ctx.at(gauge.line) {
        c.set_style(line_style(usage.fill()));
    }
}

/// DEBUG: remove with its one call in `spawn_item`. Sweeps the gauge from
/// 0 to 100 and back, one point every 40 ms, to check how it looks.
#[allow(dead_code)]
fn debug_sweep(s: &mut Spawner<'_, HomeItem>, gauge: Gauge) {
    let mut value: u8 = 0;
    let mut rising = true;
    s.set_interval(Duration::from_millis(40), move |ctx, _| {
        if value == 100 {
            rising = false;
        } else if value == 0 {
            rising = true;
        }
        value = if rising { value + 1 } else { value - 1 };
        show(ctx, gauge, Usage::new(value));
    });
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

/// No width: the core's column stretches it across the content box. Its
/// height is the grey number's, which the overlays measure against.
fn gauge_style() -> LayoutStyle {
    LayoutStyle::default().row().relative().shrink(0.0)
}

/// Full width, its top at `usage` of the gauge's height from the bottom.
/// Clips the primary number. Its bottom reaches `BLEED` below the gauge so
/// the digits' overshoot isn't cut, and so does its top when full. Empty,
/// it collapses to nothing so no overshoot shows in the primary colour.
fn fill_style(usage: Usage) -> LayoutStyle {
    let (top, bottom) = match usage.0 {
        0 => (percent(100.0), px(0.0)),
        100 => (px(-BLEED), px(-BLEED)),
        p => (percent(100.0 - p as f32), px(-BLEED)),
    };
    LayoutStyle::default()
        .absolute()
        .inset(Insets::new(top, px(0.0), bottom, px(0.0)))
}

/// The primary number, pinned `BLEED` above the fill box's bottom, which
/// puts it exactly over the grey one.
fn fill_number_style() -> LayoutStyle {
    LayoutStyle::default()
        .absolute()
        .inset(Insets::new(auto(), auto(), px(BLEED), px(0.0)))
}

/// Full width, its bottom on the top of the fill. The thickness is an
/// aspect ratio so it scales with the card's width.
fn line_style(fill: Val) -> LayoutStyle {
    LayoutStyle::default()
        .absolute()
        .inset(Insets::new(auto(), px(0.0), fill, px(0.0)))
        .width(percent(100.0))
        .aspect_ratio(CONTENT_W / LINE_H)
}

fn trimmed_text(string: &str, size: f32, color: ColorRole) -> TextBuilder {
    text(string)
        .variant(TextVariant::LabelMedium)
        .size(size)
        .weight(FontWeight::Regular)
        .color(color)
        .max_lines(1)
        // Trim to cap height so the padding is glyph to edge.
        .vertical_trim(VerticalTrim::CapHeight)
}

impl ItemContent for CpuUsage {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        // No position, no size, no insets on the root: HomeItem assigns the
        // outer box after this returns. Unpainted, so any area the square
        // core doesn't use stays empty.
        let root = s.spawn(parent, div().style(LayoutStyle::default().center()));
        *s.component_mut::<Paint>(root).unwrap() = Paint::None;

        let core = s.spawn(root, div().style(core_style()));
        let card = s.color(CARD_COLOR);
        *s.component_mut::<Paint>(core).unwrap() = Paint::Quad(Quad::new(card));

        let usage = Usage::current();

        let band: Handle<Text> = s.spawn(core, trimmed_text(usage.band(), LABEL_SIZE, BAND_COLOR));

        // Spawn order is draw order: grey number, then the clipped primary
        // number over it, then the line over both.
        let gauge = s.spawn(core, div().style(gauge_style()));
        let empty: Handle<Text> = s.spawn(
            gauge,
            trimmed_text(&usage.label(), NUMBER_SIZE, EMPTY_COLOR),
        );

        let fill = s.spawn(gauge, div().style(fill_style(usage)));
        s.component_mut::<Viewport>(fill).unwrap().clip = true;
        let full: Handle<Text> =
            s.spawn(fill, trimmed_text(&usage.label(), NUMBER_SIZE, FILL_COLOR));
        if let Some(mut style) = s.component_mut::<LayoutStyle>(full) {
            *style = fill_number_style();
        }

        let line = s.spawn(gauge, div().style(line_style(usage.fill())));
        let line_color = s.color(FILL_COLOR);
        *s.component_mut::<Paint>(line).unwrap() = Paint::Quad(Quad::new(line_color));

        // Centred under the gauge; the column would otherwise stretch it left.
        let title: Handle<Text> = s.spawn(core, trimmed_text("CPU", LABEL_SIZE, TITLE_COLOR));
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
            let scale = width / DESIGN;
            if !(scale > 0.0 && scale.is_finite()) {
                return;
            }
            for (t, size) in [
                (band, LABEL_SIZE),
                (title, LABEL_SIZE),
                (empty, NUMBER_SIZE),
                (full, NUMBER_SIZE),
            ] {
                if let Some(mut t) = ctx.at(t) {
                    t.set_size(size * scale);
                }
            }
        });

        // let nodes = Gauge {
        //     band,
        //     empty,
        //     full,
        //     fill,
        //     line,
        // };
        // debug_sweep(s, nodes); // DEBUG: remove with `debug_sweep`.

        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_split_into_fifths() {
        let band = |p| Usage::new(p).band();
        assert_eq!(band(0), "low");
        assert_eq!(band(19), "low");
        assert_eq!(band(20), "low-med");
        assert_eq!(band(40), "med");
        assert_eq!(band(62), "med-high");
        assert_eq!(band(80), "high");
        assert_eq!(band(100), "high");
    }

    #[test]
    fn clamps_to_one_hundred() {
        assert_eq!(Usage::new(250), Usage(100));
        assert_eq!(Usage::new(250).fill(), percent(100.0));
    }
}
