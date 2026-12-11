use mecha_wayland::prelude::*;

use super::bus::MprisDiscovery;
use super::convert::prop;
use super::event::MprisEvent;
use super::interface::{
    CAN_SEEK, DESKTOP_ENTRY, IDENTITY, METADATA, MPRIS_PREFIX, PLAYBACK_STATUS, RATE,
};
use super::media_signal::MediaSignals;
use super::players::MprisPlayers;
use super::types::{MediaPlayer, PlaybackPosition, PlaybackStatus, PlayerId, Track};

pub fn on_reply(app: &mut App, e: &MethodReply) {
    let Some(event) = MprisEvent::from_reply(app, e) else {
        return;
    };
    handle(app, event);
}

pub fn on_signal(app: &mut App, e: &SignalReceived) {
    let Some(event) = MprisEvent::from_signal(app, e) else {
        return;
    };
    handle(app, event);
}

fn handle(app: &mut App, event: MprisEvent) {
    match event {
        MprisEvent::PlayerNames(names) => {
            for name in names {
                if !name.starts_with(MPRIS_PREFIX) {
                    continue;
                }
                let Ok(name) = BusName::try_from(name) else {
                    continue;
                };
                MprisDiscovery::subscribe_player(app, name);
            }
        }
        MprisEvent::PlayerData(id, props) => {
            let player = MediaPlayer {
                id: id.clone(),
                status: PlaybackStatus::from(&props),
                position: PlaybackPosition::from(&props),
                track: Track::from(&props),
                can_seek: prop(&props, CAN_SEEK),
                desktop_entry: None,
                identity: None,
                pid: None,
                played_at: None,
            };
            app.resource_mut::<MprisPlayers>().add_player(player);
            MprisDiscovery::request_identity(app, &id);
            MprisDiscovery::request_pid(app, &id);
            app.signal(MediaSignals::NotifyPlayerArrival(id));
        }
        MprisEvent::PlayerIdentity(id, props) => {
            let text = |key| {
                let value: Option<String> = prop(&props, key);
                value.filter(|v| !v.is_empty())
            };
            let (entry, identity) = (text(DESKTOP_ENTRY), text(IDENTITY));
            if app
                .resource_mut::<MprisPlayers>()
                .set_identity(&id, entry, identity)
            {
                app.signal(MediaSignals::PlayerChanged(id));
            }
        }
        MprisEvent::PlayerPid(id, pid) => {
            if app.resource_mut::<MprisPlayers>().set_pid(&id, pid) {
                app.signal(MediaSignals::PlayerChanged(id));
            }
        }
        MprisEvent::PlayerAppeared(name) => MprisDiscovery::subscribe_player(app, name),
        MprisEvent::PlayerLeft(name) => {
            MprisDiscovery::unsubscribe_player(app, &name);
            let id = PlayerId::from(name);
            app.resource_mut::<MprisPlayers>().remove_player(&id);
            app.signal(MediaSignals::PlayerRemoved(id));
        }
        MprisEvent::PlayerUpdated(id, changed) => {
            let updated = app
                .resource_mut::<MprisPlayers>()
                .player_data_changed(&id, &changed);

            // The worked-out position drifts from the player's, and a
            // player that stops without saying so is only caught here:
            // ask for the real one whenever playback starts, stops or
            // changes track.
            if [METADATA, PLAYBACK_STATUS, RATE]
                .iter()
                .any(|&key| changed.contains_key(key))
            {
                MprisDiscovery::request_position(app, &id);
            }
            if updated {
                app.signal(MediaSignals::PlayerChanged(id));
            }
        }
        MprisEvent::Position(id, at) => {
            let updated = app.resource_mut::<MprisPlayers>().set_position(&id, at);
            if updated {
                app.signal(MediaSignals::PositionChanged(id));
            }
        }
    }
}
