use mecha_wayland::dbus::{ExportId, IncomingCall, InterfaceSpec, Value};
use mecha_wayland::prelude::*;

use super::progress::object::Progress;
use super::progress::widget::ProgressViewBuilder;

const PROGRESS: &str = "progress";

pub enum Outcome {
    Keep,
    Finish,
}

pub enum OngoingError {
    InvalidValue(&'static str),
    UnknownMember,
}

pub trait OngoingObject {
    fn segment(&self) -> &'static str;

    fn spec(&self) -> InterfaceSpec;

    fn set_property(
        &mut self,
        app: &mut App,
        export: ExportId,
        name: &str,
        value: &Value,
    ) -> Result<(), OngoingError>;

    fn call(&mut self, app: &mut App, call: &IncomingCall) -> Result<Outcome, OngoingError>;
}

pub fn object_for_hint(hint: &str, id: u32) -> Option<Box<dyn OngoingObject>> {
    match hint {
        PROGRESS => Some(Box::new(Progress::new(id))),
        _ => None,
    }
}

pub fn spawn_view<W: Widget>(s: &mut Spawner<'_, W>, parent: NodeId, hint: &str, id: u32) {
    match hint {
        PROGRESS => {
            s.spawn(
                parent,
                ProgressViewBuilder {
                    notification_id: id,
                },
            );
        }
        _ => {}
    }
}
