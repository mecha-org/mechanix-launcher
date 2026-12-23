use mecha_wayland::dbus::{Access, InterfaceSpec, Value};
use mecha_wayland::prelude::*;

use super::kind::{PERCENT, PROCESSED_BYTES, ProgressKind, TOTAL_BYTES};
use super::widget::progress::{self as widget, ProgressViewBuilder};
use crate::ongoing_dbus::interface::OngoingKind;
use crate::ongoing_dbus::object::{Call, OngoingObject};

const INTERFACE: &str = "org.mecha.Ongoing1.Progress";
const FINISH: &str = "Finish";

pub struct Progress {
    notification_id: u32,
    pub(super) percent: u32,
    pub(super) processed_bytes: u64,
    pub(super) total_bytes: u64,
}

impl OngoingObject for Progress {
    const KIND: OngoingKind = OngoingKind::Progress;
    const SEGMENT: &'static str = "Progress";
    type Change = ProgressKind;
    type View = ProgressViewBuilder;

    fn new(notification_id: u32) -> Self {
        Self {
            notification_id,
            percent: 0,
            processed_bytes: 0,
            total_bytes: 0,
        }
    }

    fn spec(&self) -> InterfaceSpec {
        InterfaceSpec::new(INTERFACE)
            .property(PERCENT, "u", Access::ReadWrite, Value::U32(self.percent))
            .property(
                PROCESSED_BYTES,
                "t",
                Access::ReadWrite,
                Value::U64(self.processed_bytes),
            )
            .property(
                TOTAL_BYTES,
                "t",
                Access::ReadWrite,
                Value::U64(self.total_bytes),
            )
            .method(FINISH, "", "")
    }

    fn view(&self) -> ProgressViewBuilder {
        ProgressViewBuilder {
            notification_id: self.notification_id,
            percent: self.percent,
            processed_bytes: self.processed_bytes,
            total_bytes: self.total_bytes,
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

    fn call(&mut self, member: &str) -> Option<Call> {
        match member {
            FINISH => Some(Call::Finish),
            _ => None,
        }
    }
}
