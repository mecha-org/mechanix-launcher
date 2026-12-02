use std::time::Duration;

use mecha_wayland::prelude::*;

use super::interface::{MPRIS_PATH, PAUSE, PLAY_PAUSE, PLAYER_INTERFACE, SET_POSITION};
use super::media_command::MediaCommand;
use super::media_signal::MediaSignals;
use super::players::MprisPlayers;
use super::types::PlayerId;

pub fn on_command(app: &mut App, command: &MediaCommand) {
    match command {
        MediaCommand::Pause(id) => dbus_method_call(app, id, PAUSE, None),
        MediaCommand::PlayPause(id) => dbus_method_call(app, id, PLAY_PAUSE, None),
        MediaCommand::SetPosition(id, at) => set_position(app, id, *at),
    }
}

fn set_position(app: &mut App, id: &PlayerId, at: Duration) {
    let Some(track_id) = app.resource::<MprisPlayers>().track_id(id) else {
        return;
    };
    let micros = at.as_micros() as i64;

    dbus_method_call(app, id, SET_POSITION, Some((track_id, micros)));

    let updated = app.resource_mut::<MprisPlayers>().set_position(id, at);
    if updated {
        app.signal(MediaSignals::PositionChanged(id.clone()));
    }
}

fn dbus_method_call(
    app: &mut App,
    id: &PlayerId,
    method: &'static str,
    args: Option<(ObjectPath, i64)>,
) {
    let mut bus = app.resource_mut::<DBus>();
    let mut player = bus.session().object(id.0.clone(), MPRIS_PATH);
    match args {
        Some(args) => player.call_no_reply(PLAYER_INTERFACE, method, &args),
        None => player.call_no_reply(PLAYER_INTERFACE, method, &()),
    }
}
