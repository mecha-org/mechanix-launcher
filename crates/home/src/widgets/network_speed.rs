//! A network speed [`ItemContent`]: the current rate along the top (`B/S` …
//! `GB/S`), a bar graph of the recent rates in the middle, and the
//! `NETWORK` label underneath.
//!
//! Laid out like the storage and CPU widgets: `HomeItem` owns the root's
//! outer box, the square core is a padded column whose header and label sit
//! on the padding, with `SpaceBetween` putting the graph exactly between
//! them.
//!
//! The graph is a row of `BARS` bars, oldest on the left. The rightmost is
//! the current sample, in the primary colour; the rest are history in grey.
//! Bars are absolutely positioned and bottom-anchored inside the graph, so
//! their heights are plain percentages of it. Heights are scaled so the
//! average rate on screen sits at half height, like idle, unless a spike
//! needs more room: then the spike fills the graph, the others shrink, and
//! they grow back once it scrolls off. With nothing but zeros or no data on
//! screen, every bar sits at half height. Neither change is instant: the scale
//! eases to its new value over `SCALE_STEPS` updates (see [`Scale`]).
//!
//! Every `TICK` the widget asks its rate source for one sample, pushes it
//! onto the history and redraws. The source is the only thing that knows
//! where the numbers come from (see [`current_rate`]).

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
/// Width of the content box, which the graph spans.
const CONTENT_W: f32 = DESIGN - 2.0 * PADDING;
/// Height of the graph in the design.
const GRAPH_H: f32 = 40.0;
/// Number of bars, and width of one.
const BARS: usize = 18;
const BAR_W: f32 = 2.0;
/// Gap between bars, so the first and last touch the content box's edges.
const BAR_GAP: f32 = (CONTENT_W - BARS as f32 * BAR_W) / (BARS - 1) as f32;
/// Height of every bar when there's nothing to scale against.
const IDLE_SHARE: f32 = 0.5;
/// Height of a zero (or unknown) bar next to non-zero ones, so it still
/// shows as a tick.
const MIN_SHARE: f32 = 0.08;
/// Fill, before `MIN_SHARE` is added, that puts the average rate at
/// `IDLE_SHARE`, so steady traffic lines up with idle.
const AVERAGE_FILL: f64 = ((IDLE_SHARE - MIN_SHARE) / (1.0 - MIN_SHARE)) as f64;
/// How many updates a change of scale takes to play out.
const SCALE_STEPS: u32 = 5;
/// How often a new sample is taken.
const TICK: Duration = Duration::from_secs(1);
/// Font size that gives the design's cap height.
const LABEL_SIZE: f32 = 12.0;

const CARD_COLOR: ColorRole = ColorRole::SurfaceContainerLow;
const RATE_COLOR: ColorRole = ColorRole::OnSurface;
const TITLE_COLOR: ColorRole = ColorRole::OnSecondaryFixed;
const PAST_COLOR: ColorRole = ColorRole::OnSecondaryFixedVariant;
const NOW_COLOR: ColorRole = ColorRole::Primary;

/// Bytes per second; `None` when the rate is unknown.
type Rate = Option<u64>;

/// FIXME: hardcoded. The only place the rate comes from; called once per
/// `TICK` by [`run`].
fn current_rate() -> Rate {
    Some(4_200_000)
}

/// How bar heights are worked out at one moment: `max` is the rate that
/// fills the graph, and `idle` how far every bar has blended towards
/// `IDLE_SHARE` (0 is fully scaled, 1 is fully idle).
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    max: f64,
    idle: f64,
}

impl View {
    /// The bar height for `rate`, as a share of the graph.
    fn share(self, rate: Rate) -> f32 {
        let fill = (rate.unwrap_or(0) as f64 / self.max).min(1.0);
        let scaled = MIN_SHARE as f64 + (1.0 - MIN_SHARE as f64) * fill;
        (self.idle * IDLE_SHARE as f64 + (1.0 - self.idle) * scaled) as f32
    }

    /// [`View::share`] for every bar.
    fn share_all(self, rates: &[Rate; BARS]) -> [f32; BARS] {
        std::array::from_fn(|i| self.share(rates[i]))
    }
}

/// The view, easing from where it was to where the samples say it should
/// be over `SCALE_STEPS` updates. `max` moves geometrically, so each step
/// changes the bars by the same factor however far the scale jumps; a
/// linear move would hold them tiny until the very last step.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Scale {
    from: View,
    to: View,
    now: View,
    step: u32,
}

impl Scale {
    /// Settled on idle.
    fn new() -> Self {
        let idle = View {
            max: 1.0,
            idle: 1.0,
        };
        Scale {
            from: idle,
            to: idle,
            now: idle,
            step: SCALE_STEPS,
        }
    }

    /// One update towards `max`, the rate that should fill the graph (0
    /// for idle). A new target restarts the easing from the current view.
    fn update(&mut self, max: f64) {
        let to = if max <= 0.0 {
            View {
                max: self.to.max,
                idle: 1.0,
            }
        } else {
            View { max, idle: 0.0 }
        };
        if to != self.to {
            self.from = self.now;
            // Fully idle, the scale doesn't show: start from the target's.
            if self.from.idle == 1.0 {
                self.from.max = to.max;
            }
            self.to = to;
            self.step = 0;
        }
        self.step = (self.step + 1).min(SCALE_STEPS);
        let t = self.step as f64 / SCALE_STEPS as f64;
        let (a, b) = (self.from, self.to);
        self.now = View {
            max: (a.max.ln() + (b.max.ln() - a.max.ln()) * t).exp(),
            idle: a.idle + (b.idle - a.idle) * t,
        };
    }
}

/// The rate that should fill the graph: enough headroom that the average
/// sits at `AVERAGE_FILL`, but never less than the peak, so a spike always
/// fits. The average skips unknown samples, so a history still filling up
/// at startup doesn't drag it down. 0 means idle.
fn fill_rate(rates: &[Rate; BARS]) -> f64 {
    let known = rates.iter().flatten().map(|&r| r as f64);
    let (count, sum, peak) = known.fold((0usize, 0.0, 0.0f64), |(n, s, p), r| {
        (n + 1, s + r, p.max(r))
    });
    if count == 0 {
        return 0.0;
    }
    peak.max(sum / count as f64 / AVERAGE_FILL)
}

/// The last `BARS` samples, oldest first, and the scale they're drawn at.
#[derive(Debug, Clone, Copy, PartialEq)]
struct History {
    rates: [Rate; BARS],
    scale: Scale,
}

impl History {
    /// No data yet.
    fn new() -> Self {
        History {
            rates: [None; BARS],
            scale: Scale::new(),
        }
    }

    /// Drops the oldest sample, appends `rate` as the current one and
    /// moves the scale one step towards the samples now on screen.
    fn push(&mut self, rate: Rate) {
        self.rates.rotate_left(1);
        self.rates[BARS - 1] = rate;
        self.scale.update(fill_rate(&self.rates));
    }

    fn current(&self) -> Rate {
        self.rates[BARS - 1]
    }

    /// Each bar's height as a share of the graph, in `MIN_SHARE..=1.0`,
    /// at the current scale; all `IDLE_SHARE` once settled on idle.
    fn shares(&self) -> [f32; BARS] {
        self.scale.now.share_all(&self.rates)
    }
}

/// `rate` in decimal units, upper case: `512 B/S`, `4.2 MB/S`, `37 KB/S`.
/// One decimal below 10, whole numbers above; `-- B/S` when unknown.
fn label(rate: Rate) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let Some(bytes) = rate else {
        return "-- B/S".to_owned();
    };
    let mut v = bytes as f64;
    let mut unit = 0;
    // 999.5 would round to "1000", so it already belongs to the next unit.
    while v >= 999.5 && unit < UNITS.len() - 1 {
        v /= 1000.0;
        unit += 1;
    }
    if unit > 0 && v < 9.95 {
        format!("{v:.1} {}/S", UNITS[unit])
    } else {
        format!("{v:.0} {}/S", UNITS[unit])
    }
}

/// A network card: how fast data is moving.
pub struct NetworkSpeed;

/// The nodes that change with the samples.
#[derive(Clone, Copy)]
struct Graph {
    rate: Handle<Text>,
    bars: [Handle<Div>; BARS],
}

/// Writes `history` into the card: the current rate and every bar's height.
fn show(ctx: &mut Context<'_, HomeItem>, graph: Graph, history: &History) {
    if let Some(mut t) = ctx.at(graph.rate) {
        t.set_text(label(history.current()));
    }
    for (i, share) in history.shares().into_iter().enumerate() {
        if let Some(mut c) = ctx.at(graph.bars[i]) {
            c.set_style(bar_style(i, share));
        }
    }
}

/// Every `every`, pushes one sample from `source` and redraws.
fn run(
    s: &mut Spawner<'_, HomeItem>,
    graph: Graph,
    mut history: History,
    every: Duration,
    mut source: impl FnMut() -> Rate + 'static,
) {
    s.set_interval(every, move |ctx, _| {
        history.push(source());
        show(ctx, graph, &history);
    });
}

/// DEBUG: a scripted source for `run`, looping forever: no data, idle,
/// a ramp up, steady traffic, a small spike, a huge spike, a decay back
/// down and idle again. Use with a short period to watch it play out.
#[allow(dead_code)]
fn debug_sweep() -> impl FnMut() -> Rate + 'static {
    let mut script: Vec<Rate> = Vec::new();
    // No data, then idle: all bars stay at half height.
    script.extend([None; 6]);
    script.extend([Some(0); 20]);
    // Ramp from 300 B/s to ~5 MB/s, geometrically, through every unit.
    script.extend((0..20).map(|i| Some((300.0 * 1.63f64.powi(i)) as u64)));
    // Steady ~2 MB/s with some jitter.
    let jitter = |i: u64| 1_600_000 + (i * 7919 % 11) * 80_000;
    script.extend((0..20).map(|i| Some(jitter(i))));
    // A lone 80 MB/s spike: the rest shrink until it scrolls off.
    script.push(Some(80_000_000));
    script.extend((0..BARS as u64 + 4).map(|i| Some(jitter(i))));
    // A 1.5 GB/s burst, then decay back to nothing.
    script.extend([Some(1_500_000_000), Some(1_200_000_000)]);
    script.extend((0..16).map(|i| Some((900_000_000.0 * 0.45f64.powi(i)) as u64)));
    script.extend([Some(0); BARS + 6]);

    let mut i = 0;
    move || {
        let rate = script[i];
        i = (i + 1) % script.len();
        rate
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

/// Full content width, its height an aspect ratio so it scales with the
/// card. The bars are positioned against it.
fn graph_style() -> LayoutStyle {
    LayoutStyle::default()
        .relative()
        .width(percent(100.0))
        .aspect_ratio(CONTENT_W / GRAPH_H)
        .shrink(0.0)
}

/// Bar `i` (0 is the oldest), standing on the graph's bottom, `share` of
/// its height tall.
fn bar_style(i: usize, share: f32) -> LayoutStyle {
    let left = pct(i as f32 * (BAR_W + BAR_GAP), CONTENT_W);
    LayoutStyle::default()
        .absolute()
        .inset(Insets::new(auto(), auto(), px(0.0), left))
        .width(pct(BAR_W, CONTENT_W))
        .height(percent(share.clamp(0.0, 1.0) * 100.0))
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

impl ItemContent for NetworkSpeed {
    fn spawn_item(&self, s: &mut Spawner<'_, HomeItem>, parent: NodeId) -> Handle<Div> {
        // No position, no size, no insets on the root: HomeItem assigns the
        // outer box after this returns. Unpainted, so any area the square
        // core doesn't use stays empty.
        let root = s.spawn(parent, div().style(LayoutStyle::default().center()));
        *s.component_mut::<Paint>(root).unwrap() = Paint::None;

        let core = s.spawn(root, div().style(core_style()));
        let card = s.color(CARD_COLOR);
        *s.component_mut::<Paint>(core).unwrap() = Paint::Quad(Quad::new(card));

        // Draw the first sample right away rather than one tick late.
        let mut history = History::new();
        history.push(current_rate());

        let rate: Handle<Text> = s.spawn(core, label_text(&label(history.current()), RATE_COLOR));

        let graph_div = s.spawn(core, div().style(graph_style()));
        let past = s.color(PAST_COLOR);
        let now = s.color(NOW_COLOR);
        let shares = history.shares();
        let bars = std::array::from_fn(|i| {
            let bar = s.spawn(graph_div, div().style(bar_style(i, shares[i])));
            let color = if i == BARS - 1 { now } else { past };
            *s.component_mut::<Paint>(bar).unwrap() = Paint::Quad(Quad::new(color));
            bar
        });

        // Centred under the graph; the column would otherwise stretch it left.
        let title: Handle<Text> = s.spawn(core, label_text("NETWORK", TITLE_COLOR));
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
            for t in [rate, title] {
                if let Some(mut t) = ctx.at(t) {
                    t.set_size(size);
                }
            }
        });

        let graph = Graph { rate, bars };
        run(s, graph, history, TICK, current_rate);
        // DEBUG: swap for the line above to play the scripted scenario.
        // run(s, graph, history, Duration::from_millis(250), debug_sweep());

        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_pick_units() {
        assert_eq!(label(None), "-- B/S");
        assert_eq!(label(Some(0)), "0 B/S");
        assert_eq!(label(Some(999)), "999 B/S");
        assert_eq!(label(Some(1_000)), "1.0 KB/S");
        assert_eq!(label(Some(37_400)), "37 KB/S");
        assert_eq!(label(Some(4_200_000)), "4.2 MB/S");
        assert_eq!(label(Some(9_960_000)), "10 MB/S");
        assert_eq!(label(Some(999_600_000)), "1.0 GB/S");
        assert_eq!(label(Some(5_000_000_000_000)), "5000 GB/S");
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn idle_or_unknown_is_half_height() {
        let mut h = History::new();
        assert!(h.shares().iter().all(|&s| s == IDLE_SHARE));
        for _ in 0..BARS {
            h.push(Some(0));
        }
        assert!(h.shares().iter().all(|&s| s == IDLE_SHARE));
    }

    #[test]
    fn spike_fills_the_graph_once_settled() {
        let mut h = History::new();
        for _ in 0..BARS {
            h.push(Some(10));
        }
        h.push(Some(1_000));
        for _ in 1..SCALE_STEPS {
            h.push(Some(10));
        }
        let shares = h.shares();
        let spike = BARS - SCALE_STEPS as usize;
        assert!(close(shares[spike], 1.0));
        assert!(close(
            shares[BARS - 1],
            MIN_SHARE + (1.0 - MIN_SHARE) * 0.01
        ));
    }

    #[test]
    fn spike_eases_out_over_scale_steps() {
        let mut h = History::new();
        h.push(Some(1_000_000));
        for _ in 0..BARS {
            h.push(Some(10));
        }
        // The spike just scrolled off: the first step of the easing.
        let mut last = h.shares()[BARS - 1];
        assert!(last < 1.0);
        for step in 2..=SCALE_STEPS {
            h.push(Some(10));
            let share = h.shares()[BARS - 1];
            assert!(share > last, "step {step} should grow the bars");
            last = share;
        }
        // Back to steady traffic: half height, like idle.
        assert!(h.shares().iter().all(|&s| close(s, IDLE_SHARE)));
    }

    #[test]
    fn steady_rate_sits_at_half_height() {
        let mut h = History::new();
        // From the first sample, while the history is still filling up.
        for _ in 0..BARS {
            h.push(Some(4_200_000));
            assert!(close(h.shares()[BARS - 1], IDLE_SHARE));
        }
    }

    #[test]
    fn idle_blends_in_and_out() {
        let mut h = History::new();
        h.push(Some(100));
        h.push(Some(300));
        // One step from idle towards the scale: the spike is still short.
        let spike = h.shares()[BARS - 1];
        assert!(spike > IDLE_SHARE && spike < 1.0);
        for _ in 0..BARS + SCALE_STEPS as usize {
            h.push(Some(0));
        }
        assert!(h.shares().iter().all(|&s| close(s, IDLE_SHARE)));
    }
}
