use crate::action_button::{ActionButton, ActionButtonBuilder, ChipFill};
use crate::actions::NotificationActions;
use crate::notify_signal::NotificationSignal::InvokeAction;
use crate::style::space;
use mecha_wayland::prelude::*;

pub struct ActionPressed(pub String);
impl Event for ActionPressed {}

pub struct ToggleActions(pub bool);
impl Event for ToggleActions {}

pub struct CardActionsBuilder {
    pub notification_id: u32,
    pub slot: NodeId,
    pub actions: NotificationActions,
}

pub struct CardActions {
    buttons: Vec<Handle<ActionButton>>,
}

impl Build for CardActionsBuilder {
    type Widget = CardActions;
}

impl Widget for CardActions {
    type Builder = CardActionsBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = row_style();
        s.on::<ToggleActions>(me, |ctx, e| {
            ctx.set_display(if e.0 { Display::Flex } else { Display::Hidden });
        });

        let id = b.notification_id;
        s.on::<Clicked>(me, |ctx, _| ctx.stop_propagation());
        let mut buttons = Vec::new();
        for (i, (key, label)) in b.actions.buttons().enumerate() {
            let fill = if i == 0 {
                ChipFill::Filled
            } else {
                ChipFill::Outlined
            };
            let button = s.spawn(
                me,
                ActionButtonBuilder {
                    key: key.to_string(),
                    label: label.to_string(),
                    fill,
                    notification_id: id,
                    slot: b.slot,
                    bar: me,
                },
            );
            let key = key.to_string();
            s.on::<Clicked>(button, move |ctx, _| {
                let child = ctx.widget::<ActionButton>(button).and_then(|b| b.child);
                let Some(child) = child else {
                    ctx.signal(InvokeAction(id, key.clone()));
                    return;
                };
                ctx.emit(ActionPressed(key.clone()), child);
            });
            buttons.push(button);
        }
        CardActions { buttons }
    }
}

impl CardActions {
    pub fn len(&self) -> usize {
        self.buttons.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buttons.is_empty()
    }
}

fn row_style() -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .width(percent(100.0))
        .gap(px(space::ACTION_GAP.dp()))
        .align_items(Align::Center)
        .display(Display::Hidden)
}
