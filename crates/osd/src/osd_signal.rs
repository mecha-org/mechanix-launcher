use crate::module::show_osd;
use mecha_wayland::prelude::*;
use services::{Key, KeyAction};

#[derive(Clone, Copy)]
pub enum OsdKind {
    Volume,
}

pub struct ShowOsd(pub OsdKind);
impl Event for ShowOsd {}

const RAISE_VOLUME: &str = "XF86AudioRaiseVolume";
const LOWER_VOLUME: &str = "XF86AudioLowerVolume";

pub fn on_key(app: &mut App, e: &Key) {
    let KeyAction::Pressed { .. } = e.action else {
        return;
    };
    let kind = match e.accelerator {
        RAISE_VOLUME | LOWER_VOLUME => OsdKind::Volume,
        _ => return,
    };
    show_osd(app, kind);
}
