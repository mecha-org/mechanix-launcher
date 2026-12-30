use mecha_wayland::dbus::{IncomingCall, InterfaceSpec, Value};
use mecha_wayland::prelude::*;

use super::interface::{CardPlace, OngoingKind};
use super::methods::ParseError;

pub trait OngoingObject: Sized + 'static {
    const KIND: OngoingKind;
    const SEGMENT: &'static str;
    type Change: Copy;
    type View: Build;

    fn new(notification_id: u32) -> Self;
    fn spec(&self) -> InterfaceSpec;
    fn view(&self, place: CardPlace) -> Self::View;

    fn set(&mut self, name: &str, value: &Value) -> Option<Self::Change>;
    fn value(change: Self::Change) -> Value;
    fn changed(app: &mut App, notification_id: u32, change: Self::Change);

    fn call(app: &mut App, notification_id: u32, call: &IncomingCall) -> Result<(), ParseError>;

    fn client_gone(app: &mut App, notification_id: u32);
}
