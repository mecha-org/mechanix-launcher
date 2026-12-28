use mecha_wayland::prelude::*;

use crate::action_button::{ActionButton, ActionButtonBuilder, ActionsPropagation, ChipFill};
use crate::card_actions::ActionPressed;
use crate::ongoing_dbus::progress::action::{ProgressAction, ProgressActionTapped};
use crate::ongoing_dbus::progress::action_set::ActionSet;
use crate::style::space;

pub struct SetActions(pub ActionSet);
impl Event for SetActions {}

pub struct ProgressActionsBuilder {
    pub notification_id: u32,
    pub actions: ActionSet,
}

pub struct ProgressActions {
    notification_id: u32,
    buttons: Vec<Handle<ActionButton>>,
}

impl Build for ProgressActionsBuilder {
    type Widget = ProgressActions;
}

impl Widget for ProgressActions {
    type Builder = ProgressActionsBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        if let Some(mut style) = s.component_mut::<LayoutStyle>(me) {
            *style = row_style().display(row_display(b.actions));
        }
        s.on::<Clicked>(me, |ctx, _| ctx.stop_propagation());
        s.on::<SetActions>(me, |ctx, e| set_actions(ctx, e.0));
        s.on::<ActionPressed>(me, |ctx, e| action_pressed(ctx, &e.0));

        let buttons = button_builders(me.id(), &b.actions)
            .map(|button| s.spawn(me, button))
            .collect();
        ProgressActions {
            notification_id: b.notification_id,
            buttons,
        }
    }
}

fn action_pressed(ctx: &mut Context<'_, ProgressActions>, key: &str) {
    let Some(action) = ProgressAction::parse(key) else {
        return;
    };
    let notification_id = ctx.me().notification_id;
    ctx.signal(ProgressActionTapped {
        notification_id,
        action,
    });
}

// TODO: Make it more performant by eliminating the loop that removes the buttons and then builds it with changed buttons?
fn set_actions(ctx: &mut Context<'_, ProgressActions>, actions: ActionSet) {
    let me = ctx.handle();
    let old = std::mem::take(&mut ctx.me().buttons);
    for button in old {
        ctx.remove(button);
    }
    let buttons = button_builders(me.id(), &actions)
        .map(|button| ctx.spawn(me, button))
        .collect();
    ctx.me().buttons = buttons;
    ctx.set_display(row_display(actions));
}

fn button_builders(row: NodeId, actions: &ActionSet) -> impl Iterator<Item = ActionButtonBuilder> {
    actions.iter().enumerate().map(move |(i, action)| {
        let fill = match i {
            0 => ChipFill::Filled,
            _ => ChipFill::Outlined,
        };
        ActionButtonBuilder {
            key: action.name().to_string(),
            label: action.label().to_string(),
            fill,
            propagation: ActionsPropagation::External(row),
        }
    })
}

fn row_display(actions: ActionSet) -> Display {
    if actions.is_empty() {
        Display::Hidden
    } else {
        Display::Flex
    }
}

fn row_style() -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .width(percent(100.0))
        .gap(px(space::ACTION_GAP.dp()))
        .align_items(Align::Center)
}
