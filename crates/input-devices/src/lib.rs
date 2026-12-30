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
//!   game too. It is heard in one of two ways:
//!   - Through InputPlumber where that runs ([`InputPlumberModule`]): the
//!     shell's use of it stays unheard by the apps, by [`GamepadRoute`]. They
//!     see an [`EmulatedPad`] in its place, and hear Guide by [`SendGuide`].
//!   - Else directly: its node is read beside the game, never grabbed. Its
//!     sticks and triggers are [`GamepadAxis`]s.
//! - Read directly, they map by SDL's mapping for the pad (its controller database, then
//!   `SDL_GAMECONTROLLERCONFIG` over it), else by the kernel's gamepad layout.
//! - What is tracked is decided in `classify.rs`, a udev rule's
//!   `MECHANIX_INPUT_DEVICE` first (see `resources/udev/`). Built-in
//!   keyboards and controls are not.
//!
//! It depends on `app`, `ring` and `dbus` only.

mod classify;
mod gamepad;
mod inputplumber;
mod module;
mod registry;
mod source;
mod types;

pub use inputplumber::InputPlumberModule;
pub use module::InputDevicesModule;
pub use types::{
    Axis, Bus, Button, DeviceAttached, DeviceDetached, DeviceId, EmulatedPad, GamepadAxis,
    GamepadButton, GamepadLost, GamepadRoute, InputDevice, InputDevices, InputNode, Kind,
    SendGuide, UnknownButton,
};
