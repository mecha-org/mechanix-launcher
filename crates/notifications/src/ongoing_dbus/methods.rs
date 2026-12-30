use mecha_wayland::dbus::{FromBody, IncomingCall, PropMap};
use mecha_wayland::prelude::*;

use super::bus::reply_error;
use super::constants::{
    CREATE, ERROR_FAILED, ERROR_INVALID_ARGS, ERROR_UNKNOWN_KIND, ERROR_UNKNOWN_METHOD,
    GET_CAPABILITIES,
};
use super::interface::{Details, OngoingKind};
use super::objects;
use super::progress::object::Progress;
use crate::notify_signal::NotificationSignal::AddNotification;

pub type CreateArgs = (String, String, String, String, PropMap);

pub enum OngoingMethod {
    Create(CreateArgs),
    GetCapabilities,
}

pub enum ParseError {
    UnknownMethod,
    InvalidArgs,
    UnexpectedMessage,
    UnknownOutcome,
}

impl OngoingMethod {
    pub fn parse(call: &IncomingCall) -> Result<Self, ParseError> {
        match call.member().as_str() {
            CREATE => args::<CreateArgs>(call).map(Self::Create),
            GET_CAPABILITIES => Ok(Self::GetCapabilities),
            _ => Err(ParseError::UnknownMethod),
        }
    }
}

impl ParseError {
    pub fn reply(&self) -> (&'static str, &'static str) {
        match self {
            Self::UnknownMethod => (ERROR_UNKNOWN_METHOD, "no such method"),
            Self::InvalidArgs => (ERROR_INVALID_ARGS, "malformed arguments"),
            Self::UnexpectedMessage => (ERROR_INVALID_ARGS, "only a failed job takes a message"),
            Self::UnknownOutcome => (ERROR_INVALID_ARGS, "no such outcome"),
        }
    }
}

pub(super) fn args<T: FromBody>(call: &IncomingCall) -> Result<T, ParseError> {
    call.args::<T>().map_err(|_| ParseError::InvalidArgs)
}

pub fn create(app: &mut App, call: &IncomingCall, args: CreateArgs) {
    let (kind, app_name, app_icon, title, _hints) = args;
    let Some(kind) = OngoingKind::parse(&kind) else {
        return reply_error(app, call, ERROR_UNKNOWN_KIND, "no such kind");
    };
    let id = Details::new(app_name.clone(), app_icon, title).add_entry(app, kind);
    Details::set_owner(app, id, call.sender().cloned());

    let path = match kind {
        OngoingKind::Progress => objects::create::<Progress>(app, id),
    };
    let Some(path) = path else {
        Details::drop_entry(app, id);
        return reply_error(app, call, ERROR_FAILED, "could not create the object");
    };
    app.signal(AddNotification(id, app_name));
    app.resource_mut::<DBus>().reply(call, &(path,));
}

pub fn capabilities(app: &mut App, call: &IncomingCall) {
    let kinds: Vec<&str> = OngoingKind::ALL.iter().map(|kind| kind.name()).collect();
    app.resource_mut::<DBus>().reply(call, &(kinds,));
}
