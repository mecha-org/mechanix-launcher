use std::time::Duration;

use super::PlayerId;
use mecha_wayland::prelude::*;

pub enum MediaCommand {
    Pause(PlayerId),
    PlayPause(PlayerId),
    SetPosition(PlayerId, Duration),
}

impl Signal for MediaCommand {}
