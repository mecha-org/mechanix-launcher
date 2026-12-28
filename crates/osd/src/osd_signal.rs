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

/// The OSD a volume key press asks for, if it is one.
pub fn key_kind(e: &Key) -> Option<OsdKind> {
    let KeyAction::Pressed { .. } = e.action else {
        return None;
    };
    match &*e.accelerator {
        RAISE_VOLUME | LOWER_VOLUME => Some(OsdKind::Volume),
        _ => None,
    }
}

pub fn on_key(app: &mut App, e: &Key) {
    if let Some(kind) = key_kind(e) {
        show_osd(app, kind);
    }
}
