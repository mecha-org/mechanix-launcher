use mecha_wayland::dbus::{InterfaceSpec, Value};
use mecha_wayland::prelude::*;

use super::interface::OngoingKind;

pub enum Call {
    Finish,
}

pub trait OngoingObject: Sized + 'static {
    const KIND: OngoingKind;
    const SEGMENT: &'static str;
    type Change: Copy;
    type View: Build;

    fn new(notification_id: u32) -> Self;
    fn spec(&self) -> InterfaceSpec;
    fn view(&self) -> Self::View;

    fn set(&mut self, name: &str, value: &Value) -> Option<Self::Change>;
    fn value(change: Self::Change) -> Value;
    fn changed(app: &mut App, notification_id: u32, change: Self::Change);

    fn call(&mut self, member: &str) -> Option<Call>;
}
