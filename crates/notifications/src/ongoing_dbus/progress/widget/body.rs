use mecha_wayland::mechanix_widgets::prelude::TextContextExt;
use mecha_wayland::mechanix_widgets::{self as mw, SliderContextExt, SliderSize, slider};
use mecha_wayland::prelude::*;

use super::label::{self, bytes_label};
use crate::ongoing_dbus::progress::outcome::Outcome;
use crate::ongoing_dbus::progress::value::{Count, ProgressValue, ProgressValues};
use crate::style::{color, size, space};

pub struct SetValue(pub ProgressValue);
impl Event for SetValue {}

pub struct SetOutcome(pub Outcome);
impl Event for SetOutcome {}

pub struct ProgressBodyBuilder {
    pub values: ProgressValues,
    pub outcome: Option<Outcome>,
}

pub struct ProgressBody {
    label: Handle<mw::Text>,
    bar: Handle<mw::Slider>,
    values: ProgressValues,
    outcome: Option<Outcome>,
}

impl Build for ProgressBodyBuilder {
    type Widget = ProgressBody;
}

impl Widget for ProgressBody {
    type Builder = ProgressBodyBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        if let Some(mut style) = s.component_mut::<LayoutStyle>(me) {
            *style = column_style();
        }
        let label = s.spawn(me, label::text(label_text(b.outcome.as_ref(), b.values)));
        let bar = s.spawn(
            me,
            slider()
                .size(SliderSize::XSmall)
                .tick_gap(0.0)
                .tick_height(px(size::MEDIA_BAR))
                .thumb_height(size::MEDIA_BAR_ROW)
                .active_color(color::MEDIA_PLAYED)
                .inactive_color(color::MEDIA_UNPLAYED)
                .range(0.0, 100.0)
                .value(bar_value(b.values))
                .length(percent(100.0))
                .show_value(false)
                .disabled(true),
        );

        s.on::<SetValue>(me, |ctx, e| ctx.set_value(e.0));
        s.on::<SetOutcome>(me, |ctx, e| ctx.set_outcome(e.0.clone()));

        ProgressBody {
            label,
            bar,
            values: b.values,
            outcome: b.outcome,
        }
    }
}

pub trait ProgressBodyExt {
    fn set_value(&mut self, value: ProgressValue);
    fn set_outcome(&mut self, outcome: Outcome);
}

impl ProgressBodyExt for Context<'_, ProgressBody> {
    fn set_value(&mut self, value: ProgressValue) {
        value.apply(&mut self.me().values);
        refresh_bar(self);
        refresh_label(self);
    }

    fn set_outcome(&mut self, outcome: Outcome) {
        self.me().outcome = Some(outcome);
        refresh_label(self);
    }
}

fn refresh_bar(ctx: &mut Context<'_, ProgressBody>) {
    let body = ctx.me();
    let bar = body.bar;
    let value = bar_value(body.values);
    let Some(mut bar) = ctx.at(bar) else {
        return;
    };
    bar.set_value(value);
}

fn refresh_label(ctx: &mut Context<'_, ProgressBody>) {
    let body = ctx.me();
    let label = body.label;
    let content = label_text(body.outcome.as_ref(), body.values);
    let Some(mut label) = ctx.at(label) else {
        return;
    };
    label.set_text(content);
}

fn label_text(outcome: Option<&Outcome>, values: ProgressValues) -> String {
    if let Some(outcome) = outcome {
        return outcome.label().to_string();
    }
    let ProgressValues { bytes, items, .. } = values;
    if items != Count::default() {
        return values.item_unit.label(items);
    }
    bytes_label(bytes)
}

fn bar_value(values: ProgressValues) -> f32 {
    [values.bytes, values.items, values.percent]
        .into_iter()
        .find_map(Count::filled)
        .unwrap_or(0.0)
}

fn column_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .gap(px(space::TITLE_TO_BODY.dp()))
        .width(percent(100.0))
        .min_width(px(0.0))
        .shrink(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ongoing_dbus::progress::value::CountPart;

    #[test]
    fn items_label_the_card_and_bytes_fill_the_bar() {
        let mut values = ProgressValues::default();
        ProgressValue::Percent(10).apply(&mut values);
        assert_eq!(bar_value(values), 10.0);

        ProgressValue::Items(CountPart::Total(20)).apply(&mut values);
        ProgressValue::Items(CountPart::Processed(4)).apply(&mut values);
        assert_eq!(bar_value(values), 20.0);

        ProgressValue::Bytes(CountPart::Total(200)).apply(&mut values);
        ProgressValue::Bytes(CountPart::Processed(100)).apply(&mut values);
        assert_eq!(bar_value(values), 50.0);
        assert_eq!(label_text(None, values), "4 of 20 items");
    }
}
