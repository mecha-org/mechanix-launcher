use std::time::Duration;

use super::PlayerId;
use mecha_wayland::prelude::*;

#[derive(Signal)]
pub enum MediaCommand {
    Pause(PlayerId),
    PlayPause(PlayerId),
    SetPosition(PlayerId, Duration),
}
