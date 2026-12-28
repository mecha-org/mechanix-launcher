use mecha_wayland::dbus::{Access, IncomingCall, InterfaceSpec, Value};
use mecha_wayland::prelude::*;

use super::action::ACTION_INVOKED;
use super::action_set::ActionSet;
use super::kind::{ACTIONS, ProgressKind};
use super::outcome::Outcome;
use super::value::{PERCENT, PROCESSED_BYTES, ProgressValues, TOTAL_BYTES};
use super::widget::body::ProgressBodyBuilder;
use super::widget::progress::{self as widget, ProgressViewBuilder};
use crate::headsup::headsup_signal;
use crate::ongoing_dbus::interface::{CardPlace, OngoingKind};
use crate::ongoing_dbus::methods::{self, ParseError};
use crate::ongoing_dbus::object::OngoingObject;
use crate::ongoing_dbus::objects::{self, Objects};

pub(super) const INTERFACE: &str = "org.mecha.Ongoing1.Progress";
const FINISH: &str = "Finish";

pub struct Progress {
    notification_id: u32,
    pub(super) values: ProgressValues,
    pub(super) actions: ActionSet,
    outcome: Option<Outcome>,
}

impl OngoingObject for Progress {
    const KIND: OngoingKind = OngoingKind::Progress;
    const SEGMENT: &'static str = "Progress";
    type Change = ProgressKind;
    type View = ProgressViewBuilder;

    fn new(notification_id: u32) -> Self {
        Self {
            notification_id,
            values: ProgressValues::default(),
            actions: ActionSet::default(),
            outcome: None,
        }
    }

    fn spec(&self) -> InterfaceSpec {
        InterfaceSpec::new(INTERFACE)
            .property(
                PERCENT,
                "u",
                Access::ReadWrite,
                Value::U32(self.values.percent),
            )
            .property(
                PROCESSED_BYTES,
                "t",
                Access::ReadWrite,
                Value::U64(self.values.processed_bytes),
            )
            .property(
                TOTAL_BYTES,
                "t",
                Access::ReadWrite,
                Value::U64(self.values.total_bytes),
            )
            .property(ACTIONS, "as", Access::ReadWrite, self.actions.value())
            .method(FINISH, "u", "")
            .signal(ACTION_INVOKED, "s")
    }

    fn view(&self, place: CardPlace) -> ProgressViewBuilder {
        let actions = match (place, self.outcome) {
            (CardPlace::Drawer, None) => self.actions,
            _ => ActionSet::default(),
        };
        ProgressViewBuilder {
            notification_id: self.notification_id,
            place,
            body: ProgressBodyBuilder {
                values: self.values,
                outcome: self.outcome,
            },
            actions,
        }
    }

    fn set(&mut self, name: &str, value: &Value) -> Option<ProgressKind> {
        let kind = ProgressKind::parse(name, value)?;
        kind.apply(self);
        Some(kind)
    }

    fn value(change: ProgressKind) -> Value {
        change.value()
    }

    fn changed(app: &mut App, notification_id: u32, change: ProgressKind) {
        widget::update(app, notification_id, change);
    }

    fn call(app: &mut App, notification_id: u32, call: &IncomingCall) -> Result<(), ParseError> {
        match call.member().as_str() {
            FINISH => {
                let (outcome,) = methods::args::<(u32,)>(call)?;
                finish(app, notification_id, Outcome::from(outcome));
                Ok(())
            }
            _ => Err(ParseError::UnknownMethod),
        }
    }
}

fn finish(app: &mut App, notification_id: u32, outcome: Outcome) {
    let mut objects = app.resource_mut::<Objects<Progress>>();
    if let Some(progress) = objects.object_mut(notification_id) {
        progress.outcome = Some(outcome);
    }
    drop(objects);

    objects::close::<Progress>(app, notification_id);
    widget::finish(app, notification_id, outcome);
    headsup_signal::show(app, notification_id);
}
