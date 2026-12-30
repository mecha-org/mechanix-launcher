use mecha_wayland::prelude::*;

use super::actions::{ProgressActions, ProgressActionsBuilder, SetActions};
use super::body::{ProgressBody, ProgressBodyBuilder, SetOutcome, SetValue};
use crate::ongoing_dbus::interface::CardPlace;
use crate::ongoing_dbus::progress::action::ActionType;
use crate::ongoing_dbus::progress::kind::ProgressKind;
use crate::ongoing_dbus::progress::outcome::Outcome;
use crate::style::space;

pub struct ProgressChanged(pub ProgressKind);
impl Event for ProgressChanged {}

pub struct ProgressFinished {
    outcome: Outcome,
    actions: Vec<ActionType>,
}
impl Event for ProgressFinished {}

pub struct ProgressViewBuilder {
    pub notification_id: u32,
    pub place: CardPlace,
    pub body: ProgressBodyBuilder,
    pub actions: Vec<ActionType>,
}

pub struct ProgressView {
    notification_id: u32,
    place: CardPlace,
    body: Handle<ProgressBody>,
    actions: Handle<ProgressActions>,
}

impl Build for ProgressViewBuilder {
    type Widget = ProgressView;
}

impl Widget for ProgressView {
    type Builder = ProgressViewBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        if let Some(mut style) = s.component_mut::<LayoutStyle>(me) {
            *style = column_style();
        }
        let body = s.spawn(me, b.body);
        let actions = s.spawn(
            me,
            ProgressActionsBuilder {
                notification_id: b.notification_id,
                actions: b.actions,
            },
        );

        s.on::<ProgressChanged>(me, |ctx, e| on_changed(ctx, e.0));
        s.on::<ProgressFinished>(me, |ctx, e| on_finished(ctx, e));

        ProgressView {
            notification_id: b.notification_id,
            place: b.place,
            body,
            actions,
        }
    }
}

fn on_changed(ctx: &mut Context<'_, ProgressView>, change: ProgressKind) {
    match change {
        ProgressKind::Value(value) => {
            let body = ctx.me().body;
            ctx.emit(SetValue(value), body);
        }
        ProgressKind::Actions(actions) => {
            set_actions(ctx, actions.iter().map(ActionType::Running).collect())
        }
    }
}

fn on_finished(ctx: &mut Context<'_, ProgressView>, e: &ProgressFinished) {
    let body = ctx.me().body;
    ctx.emit(SetOutcome(e.outcome.clone()), body);
    set_actions(ctx, e.actions.clone());
}

fn set_actions(ctx: &mut Context<'_, ProgressView>, actions: Vec<ActionType>) {
    if ctx.me().place == CardPlace::Banner {
        return;
    }
    let row = ctx.me().actions;
    ctx.emit(SetActions(actions), row);
}

fn column_style() -> LayoutStyle {
    LayoutStyle::default()
        .column()
        .gap(px(space::TITLE_TO_BODY.dp()))
        .width(percent(100.0))
        .min_width(px(0.0))
        .shrink(0.0)
}

pub fn update(app: &mut App, notification_id: u32, change: ProgressKind) {
    for view in views(app, notification_id) {
        app.emit(ProgressChanged(change), view);
    }
}

pub fn finish(app: &mut App, notification_id: u32, outcome: Outcome, actions: Vec<ActionType>) {
    for view in views(app, notification_id) {
        let finished = ProgressFinished {
            outcome: outcome.clone(),
            actions: actions.clone(),
        };
        app.emit(finished, view);
    }
}

fn views(app: &mut App, notification_id: u32) -> Vec<NodeId> {
    app.widgets::<ProgressView>()
        .filter(|(_, view)| view.notification_id == notification_id)
        .map(|(node, _)| node)
        .collect()
}
