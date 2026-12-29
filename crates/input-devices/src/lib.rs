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
//!   game too: its node is read beside the game, never grabbed. Its
//!   sticks and triggers are [`GamepadAxis`]s.
//! - They map by SDL's mappings ([`GamepadMappings`]: its controller
//!   database, `SDL_GAMECONTROLLERCONFIG`, and the user's own), else by
//!   the kernel's gamepad layout. Settings set the user's with
//!   [`GamepadMappings::set`] and [`MappingLayer::User`], from SDL mapping
//!   strings ([`parse_mappings`]); every pad is mapped again.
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

pub use gamepad::{
    DATABASE, GamepadMappings, Guid, Mapping, MappingError, MappingLayer, parse_mappings,
};
pub use module::InputDevicesModule;
pub use types::{
    Axis, Bus, Button, DeviceAttached, DeviceDetached, DeviceId, GamepadAxis, GamepadButton,
    InputDevice, InputDevices, InputNode, Kind, UnknownButton,
};
