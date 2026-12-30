//! What the module tells: plain data, no fds or udev handles, so a daemon
//! can send it over D-Bus as it is.

use std::fmt;
use std::str::FromStr;

use app::prelude::*;

/// What a device is, by one of its input nodes. A device can be both:
/// a gamepad with a keyboard node, say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Keyboard,
    Gamepad,
}

/// One device for as long as it stays attached. Never reused within a
/// run: plugged in again, it is a new one. A gamepad heard through
/// InputPlumber has ones of its own, not in [`InputDevices`]: one for what
/// the shell gets of it, one for what the apps do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(pub u32);

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// How it is attached, from the kernel's bus type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    Usb,
    Bluetooth,
    /// Any other kernel `BUS_*`: only a udev rule's tag makes a device
    /// on one count.
    Other(u16),
}

impl Bus {
    pub(crate) const USB: u16 = 0x03;
    pub(crate) const BLUETOOTH: u16 = 0x05;

    pub(crate) fn from_raw(bustype: u16) -> Self {
        match bustype {
            Self::USB => Bus::Usb,
            Self::BLUETOOTH => Bus::Bluetooth,
            other => Bus::Other(other),
        }
    }
}

/// One evdev node of a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputNode {
    /// The node's udev syspath, which names it while it exists.
    pub syspath: String,
    /// `/dev/input/eventN`.
    pub devnode: Option<String>,
    pub kind: Kind,
}

/// One physical device: every input node it has, whatever its interfaces
/// (a keyboard's media keys are a second node, a DualShock's touchpad a
/// third).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputDevice {
    pub id: DeviceId,
    /// The kernel's name for its first node.
    pub name: String,
    pub bus: Bus,
    pub vendor: u16,
    pub product: u16,
    /// Its nodes that count, in the order they came.
    pub nodes: Vec<InputNode>,
    /// What groups its nodes: the USB device's syspath, or the Bluetooth
    /// address.
    pub(crate) key: String,
}

impl InputDevice {
    /// It has a node of `kind`.
    pub fn is(&self, kind: Kind) -> bool {
        self.nodes.iter().any(|n| n.kind == kind)
    }
}

/// Every plugged-in keyboard and gamepad, in the order they came; its changes are
/// [`OnChanged<InputDevices>`]. Read it at any time: it holds the
/// devices attached at startup too, which raise no
/// [`DeviceAttached`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputDevices {
    pub(crate) list: Vec<InputDevice>,
    pub(crate) next_id: u32,
}
impl Resource for InputDevices {}

impl InputDevices {
    /// An id for a pad heard some other way than as one of these.
    pub(crate) fn new_id(&mut self) -> DeviceId {
        self.next_id += 1;
        DeviceId(self.next_id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &InputDevice> {
        self.list.iter()
    }

    /// The devices with a node of `kind`.
    pub fn of(&self, kind: Kind) -> impl Iterator<Item = &InputDevice> {
        self.list.iter().filter(move |e| e.is(kind))
    }

    /// Some device has a node of `kind`.
    pub fn has(&self, kind: Kind) -> bool {
        self.of(kind).next().is_some()
    }

    pub fn get(&self, id: DeviceId) -> Option<&InputDevice> {
        self.list.iter().find(|e| e.id == id)
    }
}

/// A device gained its first node of `kind`: plugged in, or a node of a
/// new kind came after its first. `device` is as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceAttached {
    pub device: InputDevice,
    pub kind: Kind,
}
impl Signal for DeviceAttached {}

/// A device lost its last node of `kind`. `device` is as it was
/// before; once it has no node left, it is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceDetached {
    pub device: InputDevice,
    pub kind: Kind,
}
impl Signal for DeviceDetached {}

/// A gamepad button, by its place on a standard pad: `South` is Xbox A,
/// PlayStation Cross. The kernel's gamepad layout has no `Misc1`, paddles or
/// touchpad, so not every pad's are heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    South,
    East,
    North,
    West,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    /// Back, View, Share, Minus.
    Select,
    /// Start, Menu, Options, Plus.
    Start,
    /// Home, Guide, Xbox, PS.
    Guide,
    LeftStick,
    RightStick,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
    /// Xbox Share, PlayStation microphone, Switch capture.
    Misc1,
    /// Back paddles: upper right, upper left, lower right, lower left.
    Paddle1,
    Paddle2,
    Paddle3,
    Paddle4,
    /// A PlayStation pad's touchpad, clicked.
    Touchpad,
}

impl Button {
    pub const ALL: [Button; 23] = [
        Button::South,
        Button::East,
        Button::North,
        Button::West,
        Button::LeftShoulder,
        Button::RightShoulder,
        Button::LeftTrigger,
        Button::RightTrigger,
        Button::Select,
        Button::Start,
        Button::Guide,
        Button::LeftStick,
        Button::RightStick,
        Button::DPadUp,
        Button::DPadDown,
        Button::DPadLeft,
        Button::DPadRight,
        Button::Misc1,
        Button::Paddle1,
        Button::Paddle2,
        Button::Paddle3,
        Button::Paddle4,
        Button::Touchpad,
    ];
}

/// By its name here, whatever the case, as settings write it.
impl FromStr for Button {
    type Err = UnknownButton;

    fn from_str(name: &str) -> Result<Self, UnknownButton> {
        Button::ALL
            .into_iter()
            .find(|b| format!("{b:?}").eq_ignore_ascii_case(name))
            .ok_or(UnknownButton)
    }
}

/// No [`Button`] has that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownButton;

impl fmt::Display for UnknownButton {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no such gamepad button")
    }
}

impl std::error::Error for UnknownButton {}

/// A gamepad axis, by its place on a standard pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

impl Axis {
    /// The button a trigger is too, pressed past halfway.
    pub(crate) fn trigger_button(self) -> Option<Button> {
        match self {
            Axis::LeftTrigger => Some(Button::LeftTrigger),
            Axis::RightTrigger => Some(Button::RightTrigger),
            _ => None,
        }
    }
}

/// A gamepad axis moved: a stick from -32768 to 32767
/// (left and up negative), a trigger from 0 (released) to 32767. Raw:
/// no dead zone, which is the reader's to choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GamepadAxis {
    pub pad: DeviceId,
    pub axis: Axis,
    pub value: i16,
}
impl Signal for GamepadAxis {}

/// A gamepad button went down or up. Not repeated while held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GamepadButton {
    pub pad: DeviceId,
    pub button: Button,
    pub pressed: bool,
}
impl Signal for GamepadButton {}

/// No more is heard from `pad`: it went, or is read another way from now on,
/// as another pad. What it held is let go of, and no [`GamepadButton`] says
/// so: a Guide held is not one tapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GamepadLost {
    pub pad: DeviceId,
}
impl Signal for GamepadLost {}

/// Whose the gamepads are. The shell writes it; only InputPlumber's pads
/// follow it, as the apps read any other beside us.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GamepadRoute {
    /// The apps'. Guide is ours, and what is pressed while it is held; the
    /// rest we hear beside them.
    #[default]
    Apps,
    /// Ours alone.
    Shell,
}
impl Resource for GamepadRoute {}

/// Which pad the apps should see in place of a real one. The shell writes
/// it; only InputPlumber's pads follow it. A game running sees its pad
/// reconnect when it changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EmulatedPad {
    /// The one InputPlumber has for each pad.
    #[default]
    AsShipped,
    /// The Xbox One Elite's: known everywhere, paddles too, but no gyro.
    XboxElite,
    /// Sony's DualSense: gyro and a touchpad, in games that know them.
    DualSense,
}
impl Resource for EmulatedPad {}

/// Press Guide on `pad` for the app, which never hears the real one. Done
/// once the pad is let go of, if it is then the app's; only on one that
/// InputPlumber has, as the app hears any other's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendGuide {
    pub pad: DeviceId,
}
impl Signal for SendGuide {}
