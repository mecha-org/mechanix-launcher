use mecha_wayland::dbus::{Access, ExportId, IncomingCall, InterfaceSpec, Value};
use mecha_wayland::prelude::*;

use super::kind::{PERCENT, ProgressKind};
use super::widget;
use crate::ongoing_dbus::interface::{OngoingError, OngoingObject, Outcome};
const INTERFACE: &str = "org.mecha.Ongoing1.Progress";
const FINISH: &str = "Finish";

pub struct Progress {
    notification_id: u32,
    kind: ProgressKind,
}

impl Progress {
    pub fn new(notification_id: u32) -> Self {
        Self {
            notification_id,
            kind: ProgressKind::Percent(0),
        }
    }
}

impl OngoingObject for Progress {
    fn segment(&self) -> &'static str {
        "Progress"
    }

    fn spec(&self) -> InterfaceSpec {
        InterfaceSpec::new(INTERFACE)
            .property(PERCENT, "u", Access::ReadWrite, self.kind.value())
            .method(FINISH, "", "")
    }

    fn set_property(
        &mut self,
        app: &mut App,
        export: ExportId,
        name: &str,
        value: &Value,
    ) -> Result<(), OngoingError> {
        self.kind = ProgressKind::parse(name, value)?;
        let set = app.resource_mut::<DBus>().session().set_property_value(
            export,
            name,
            self.kind.value(),
        );

        if let Err(err) = set {
            eprintln!("ongoing progress: {err:?}");
        }
        widget::update(app, self.notification_id, self.kind);
        Ok(())
    }

    fn call(&mut self, _app: &mut App, call: &IncomingCall) -> Result<Outcome, OngoingError> {
        match call.member().as_str() {
            FINISH => Ok(Outcome::Finish),
            _ => Err(OngoingError::UnknownMember),
        }
    }
}
