//! The lock screen's own settings, `org.mechanix.lockscreen`: how it looks
//! and feels, nothing that decides whether or how the session locks.

use mecha_wayland::config::mxconfig::{self, Event};
use mecha_wayland::prelude::*;

mxconfig::client!("../../schemas/org.mechanix.lockscreen.toml");

/// The settings the lock screen follows, as last read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LookAndFeel {
    /// A full PIN is checked at once, without the arrow.
    pub pin_auto_submit: bool,
}
impl Resource for LookAndFeel {}

pub(crate) fn install(app: &mut App) {
    app.init_resource::<LookAndFeel>().system(on_settings);
    app.resource_mut::<Config>().request::<LockscreenSettings>();
}

fn on_settings(app: &mut App, e: &ConfigEvent<LockscreenSettings>) {
    let auto = match &e.0 {
        Event::Opened(s) => s.pin_auto_submit(),
        Event::Changed(lockscreen_settings::Change::PinAutoSubmit(v)) => *v,
        Event::OpenFailed(err) => {
            tracing::warn!("the lock screen's settings: {err}");
            return;
        }
        _ => return,
    };
    app.resource_mut::<LookAndFeel>().pin_auto_submit = auto;
    crate::lock::refresh(app);
}
