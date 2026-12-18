use super::PlayerId;
use mecha_wayland::prelude::*;

#[derive(Signal)]
pub enum MediaSignals {
    NotifyPlayerArrival(PlayerId),
    PlayerChanged(PlayerId),
    PlayerRemoved(PlayerId),
    PositionChanged(PlayerId),
}
