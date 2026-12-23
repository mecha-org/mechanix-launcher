//! Input devices: keyboards and gamepads plugged in by USB or paired by
//! Bluetooth, for the shell to follow.
//!
//! - [`InputDevicesModule`] watches udev's input nodes. [`InputDevices`] is
//!   every one attached, a physical device with all its nodes; its changes
//!   are [`OnChanged<InputDevices>`](app::prelude::OnChanged).
//! - A device gaining its first node of a [`Kind`] raises
//!   [`DeviceAttached`]; losing its last, [`DeviceDetached`]. Not for
//!   what is attached at startup: read [`InputDevices`].
//! - A gamepad's buttons are [`GamepadButton`]s, Guide over a fullscreen
//!   game too: its node is read beside the game, never grabbed.
//! - What is tracked is decided in `classify.rs`, a udev rule's
//!   `MECHANIX_INPUT_DEVICE` first (see `resources/udev/`). Built-in
//!   keyboards and controls are not.
//!
//! It depends on `app` and `ring` only.

mod classify;
mod gamepad;
mod module;
mod registry;
mod source;
mod types;

pub use module::InputDevicesModule;
pub use types::{
    Bus, Button, DeviceAttached, DeviceDetached, DeviceId, GamepadButton, InputDevice,
    InputDevices, InputNode, Kind,
};
