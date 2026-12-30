use mecha_wayland::dbus::{Access, IncomingCall, InterfaceSpec, Value};
use mecha_wayland::prelude::*;

use super::action::ACTION_INVOKED;
use super::action_set::ActionSet;
use super::kind::{ACTIONS, ProgressKind};
use super::outcome::Outcome;
use super::value::{
    ITEM_UNIT, PERCENT, PROCESSED_BYTES, PROCESSED_ITEMS, ProgressValues, TOTAL_BYTES, TOTAL_ITEMS,
};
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
            .property(PERCENT, "u", Access::ReadWrite, Value::U32(0))
            .property(PROCESSED_BYTES, "t", Access::ReadWrite, Value::U64(0))
            .property(TOTAL_BYTES, "t", Access::ReadWrite, Value::U64(0))
            .property(PROCESSED_ITEMS, "t", Access::ReadWrite, Value::U64(0))
            .property(TOTAL_ITEMS, "t", Access::ReadWrite, Value::U64(0))
            .property(
                ITEM_UNIT,
                "s",
                Access::ReadWrite,
                Value::from(self.values.item_unit.name()),
            )
            .property(ACTIONS, "as", Access::ReadWrite, self.actions.value())
            .method(FINISH, "us", "")
            .signal(ACTION_INVOKED, "s")
    }

    fn view(&self, place: CardPlace) -> ProgressViewBuilder {
        let actions = match (place, &self.outcome) {
            (CardPlace::Drawer, None) => self.actions,
            _ => ActionSet::default(),
        };
        ProgressViewBuilder {
            notification_id: self.notification_id,
            place,
            body: ProgressBodyBuilder {
                values: self.values,
                outcome: self.outcome.clone(),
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
                let (outcome, message) = methods::args::<(u32, String)>(call)?;
                finish(app, notification_id, Outcome::parse(outcome, message)?);
                Ok(())
            }
            _ => Err(ParseError::UnknownMethod),
        }
    }

    fn client_gone(app: &mut App, notification_id: u32) {
        finish(app, notification_id, Outcome::ClientGone);
    }
}

fn finish(app: &mut App, notification_id: u32, outcome: Outcome) {
    let mut objects = app.resource_mut::<Objects<Progress>>();
    if let Some(progress) = objects.object_mut(notification_id) {
        progress.outcome = Some(outcome.clone());
    }
    drop(objects);

    objects::close::<Progress>(app, notification_id);
    widget::finish(app, notification_id, outcome);
    headsup_signal::show(app, notification_id);
}

#[cfg(test)]
mod tests {
    use mecha_wayland::dbus::{BusName, Message, ObjectPath};

    use super::*;
    use crate::notify_signal::NotificationSignal;
    use crate::ongoing_dbus::bus::object_path;
    use crate::ongoing_dbus::interface::Details;
    use crate::ongoing_dbus::module::OngoingNotificationsModule;
    use crate::tests::responsive;

    const DAEMON: &str = "org.freedesktop.DBus";
    const DAEMON_PATH: &str = "/org/freedesktop/DBus";

    fn bus() -> dbus::fake::FakeBus {
        let mut bus = dbus::fake::FakeBus::new();
        responsive::install(&mut bus.app);
        bus.app.register_component::<Role>();
        crate::headsup::install(&mut bus.app);
        bus.app.add_module(OngoingNotificationsModule);
        bus
    }

    fn job(app: &mut App, sender: &str) -> u32 {
        let details = Details::new("Files".into(), String::new(), "Copying".into());
        let id = details.add_entry(app, OngoingKind::Progress);
        Details::set_owner(app, id, Some(BusName::new(sender).unwrap()));
        objects::create::<Progress>(app, id).unwrap();
        id
    }

    fn outcome(app: &mut App, id: u32) -> Option<Outcome> {
        let mut objects = app.resource_mut::<Objects<Progress>>();
        objects.object_mut(id).unwrap().outcome.clone()
    }

    #[test]
    fn a_client_leaving_the_bus_ends_only_its_running_jobs() {
        let mut bus = bus();
        let running = job(&mut bus.app, ":1.42");
        let done = job(&mut bus.app, ":1.42");
        let other = job(&mut bus.app, ":1.43");
        finish(&mut bus.app, done, Outcome::Done);
        bus.turn();
        assert_eq!(outcome(&mut bus.app, running), None);

        let left = Message::signal(DAEMON_PATH, DAEMON, "NameOwnerChanged")
            .with_sender(DAEMON)
            .with_body(&(":1.42", ":1.42", ""));
        bus.send(left);
        bus.turn();
        assert_eq!(outcome(&mut bus.app, running), Some(Outcome::ClientGone));
        assert_eq!(outcome(&mut bus.app, done), Some(Outcome::Done));
        assert_eq!(outcome(&mut bus.app, other), None);
    }

    #[test]
    fn dismissing_cards_tells_only_the_clients_of_running_jobs() {
        let mut bus = bus();
        let running = job(&mut bus.app, ":1.42");
        let done = job(&mut bus.app, ":1.43");
        finish(&mut bus.app, done, Outcome::Done);
        bus.turn();
        bus.received();

        bus.app.signal(NotificationSignal::CloseAllNotifications);
        bus.turn();
        let sent: Vec<(String, ObjectPath)> = bus
            .received()
            .iter()
            .filter(|m| m.member().is_some_and(|m| m.as_str() == "Dismissed"))
            .map(|m| {
                let to = m.destination().unwrap().as_str().to_owned();
                let (object,) = m.body::<(ObjectPath,)>().unwrap();
                (to, object)
            })
            .collect();
        let object = object_path(Progress::SEGMENT, running).unwrap();
        assert_eq!(sent, [(":1.42".to_owned(), object)]);
    }
}
