use mecha_wayland::dbus::{Access, IncomingCall, InterfaceSpec, Value};
use mecha_wayland::prelude::*;

use super::action::{ACTION_INVOKED, ActionType, FinishAction};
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
    finish_actions: Vec<FinishAction>,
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
            finish_actions: Vec::new(),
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
            .method(FINISH, "usa(ss)", "")
            .signal(ACTION_INVOKED, "ss")
    }

    fn view(&self, place: CardPlace) -> ProgressViewBuilder {
        let actions = match place {
            CardPlace::Drawer => self.buttons(),
            CardPlace::Banner => Vec::new(),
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
                let (outcome, message, actions) =
                    methods::args::<(u32, String, Vec<(String, String)>)>(call)?;
                let outcome = Outcome::parse(outcome, message)?;
                finish(app, notification_id, outcome, FinishAction::parse(actions));
                Ok(())
            }
            _ => Err(ParseError::UnknownMethod),
        }
    }

    fn client_gone(app: &mut App, notification_id: u32) {
        if is_finished(app, notification_id) {
            return remove_actions(app, notification_id);
        }
        finish(app, notification_id, Outcome::ClientGone, Vec::new());
    }
}

impl Progress {
    fn buttons(&self) -> Vec<ActionType> {
        if self.outcome.is_none() {
            return self.actions.iter().map(ActionType::Running).collect();
        }
        let actions = self.finish_actions.iter().cloned();
        actions.map(ActionType::Finish).collect()
    }
}

fn is_finished(app: &mut App, notification_id: u32) -> bool {
    let mut objects = app.resource_mut::<Objects<Progress>>();
    objects
        .object_mut(notification_id)
        .is_some_and(|progress| progress.outcome.is_some())
}

fn remove_actions(app: &mut App, notification_id: u32) {
    let mut objects = app.resource_mut::<Objects<Progress>>();
    if let Some(progress) = objects.object_mut(notification_id) {
        progress.finish_actions.clear();
    }
    drop(objects);
    let none = ProgressKind::Actions(ActionSet::default());
    widget::update(app, notification_id, none);
}

fn finish(app: &mut App, notification_id: u32, outcome: Outcome, actions: Vec<FinishAction>) {
    let mut objects = app.resource_mut::<Objects<Progress>>();
    let Some(progress) = objects.object_mut(notification_id) else {
        return;
    };
    progress.outcome = Some(outcome.clone());
    progress.finish_actions = actions;
    let buttons = progress.buttons();
    drop(objects);

    objects::close::<Progress>(app, notification_id);
    widget::finish(app, notification_id, outcome, buttons);
    headsup_signal::show(app, notification_id);
}

#[cfg(test)]
mod tests {
    use mecha_wayland::dbus::{BusName, Message, ObjectPath};

    use super::*;
    use crate::notification_store::NotificationStore;
    use crate::notify_signal::NotificationSignal;
    use crate::ongoing_dbus::bus::object_path;
    use crate::ongoing_dbus::interface::Details;
    use crate::ongoing_dbus::module::OngoingNotificationsModule;
    use crate::ongoing_dbus::progress::action::{ProgressAction, ProgressActionTapped};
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

    fn open() -> Vec<FinishAction> {
        FinishAction::parse(vec![("open".into(), "Open".into())])
    }

    fn buttons(app: &mut App, id: u32) -> Vec<ActionType> {
        let mut objects = app.resource_mut::<Objects<Progress>>();
        objects.object_mut(id).unwrap().buttons()
    }

    #[test]
    fn a_client_leaving_the_bus_ends_only_its_running_jobs() {
        let mut bus = bus();
        let running = job(&mut bus.app, ":1.42");
        let done = job(&mut bus.app, ":1.42");
        let other = job(&mut bus.app, ":1.43");
        finish(&mut bus.app, done, Outcome::Done, open());
        bus.turn();
        assert_eq!(outcome(&mut bus.app, running), None);
        assert_eq!(buttons(&mut bus.app, done).len(), 1);

        let left = Message::signal(DAEMON_PATH, DAEMON, "NameOwnerChanged")
            .with_sender(DAEMON)
            .with_body(&(":1.42", ":1.42", ""));
        bus.send(left);
        bus.turn();
        assert_eq!(outcome(&mut bus.app, running), Some(Outcome::ClientGone));
        assert_eq!(outcome(&mut bus.app, done), Some(Outcome::Done));
        assert!(buttons(&mut bus.app, done).is_empty());
        assert_eq!(outcome(&mut bus.app, other), None);
    }

    #[test]
    fn dismissing_cards_tells_only_the_clients_of_running_jobs() {
        let mut bus = bus();
        let running = job(&mut bus.app, ":1.42");
        let done = job(&mut bus.app, ":1.43");
        finish(&mut bus.app, done, Outcome::Done, Vec::new());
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

    #[test]
    fn a_tapped_action_reaches_the_client_and_removes_only_a_finished_card() {
        let mut bus = bus();
        let running = job(&mut bus.app, ":1.42");
        let done = job(&mut bus.app, ":1.42");
        finish(&mut bus.app, done, Outcome::Done, open());
        bus.turn();
        bus.received();

        let pause = ActionType::Running(ProgressAction::Pause);
        let open = ActionType::Finish(open().remove(0));
        for (notification_id, action) in [(running, pause), (done, open)] {
            bus.app.signal(ProgressActionTapped {
                notification_id,
                action,
            });
        }
        bus.turn();
        bus.turn();
        let sent: Vec<(ObjectPath, (String, String))> = bus
            .received()
            .iter()
            .filter(|m| m.member().is_some_and(|m| m.as_str() == ACTION_INVOKED))
            .map(|m| (m.path().unwrap().clone(), m.body().unwrap()))
            .collect();
        let path = |id| object_path(Progress::SEGMENT, id).unwrap();
        assert_eq!(
            sent,
            [
                (path(running), ("pause".into(), String::new())),
                (path(done), ("open".into(), String::new())),
            ]
        );
        let store = bus.app.resource::<NotificationStore>();
        assert!(store.get(running).is_some());
        assert!(store.get(done).is_none());
    }
}
