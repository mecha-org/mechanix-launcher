//! Which input nodes are tracked, as what, and which nodes are one
//! device, from what udev says about them. Pure: the device source gathers
//! [`NodeInfo`].
//!
//! In order:
//! - Another seat's node is never ours (libinput's rule too, so the
//!   compositor and we agree on what is in use).
//! - A udev rule's `MECHANIX_INPUT_DEVICE` decides: `keyboard`, `gamepad` or
//!   `none`. Mecha's own extensions are tagged so, as is any device the
//!   guesses below get wrong (a mouse's receiver says it is a keyboard).
//! - Else an emulated device is not one: a remapper's virtual pad would count
//!   a pad twice. InputPlumber's are read all the same ([`emulated_pad`]).
//! - Else only USB and Bluetooth devices are: what is built in is on other
//!   buses (i2c, platform, serio).
//! - A joystick is a gamepad, but not its motion sensors' or touchpad's
//!   node; a keyboard is a keyboard (udev's `input_id`: it has the main
//!   block of keys).

use crate::types::{Bus, Kind};

/// The udev property a rule sets to decide what a device is.
pub(crate) const TAG: &str = "MECHANIX_INPUT_DEVICE";

/// What udev says about one evdev node.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NodeInfo {
    pub syspath: String,
    pub devnode: Option<String>,
    /// Its input device's `name`.
    pub name: String,
    /// The kernel's `BUS_*`, vendor and product (`id/*`).
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    /// Its input device's `uniq`: a Bluetooth device's address.
    pub uniq: String,
    /// The syspath of the USB device it is on, if any.
    pub usb_device: Option<String>,
    /// The syspath of its input device's parent (the HID device).
    pub parent: Option<String>,
    /// `ID_SEAT`; none is `seat0`.
    pub seat: Option<String>,
    /// [`TAG`].
    pub tag: Option<String>,
    /// `ID_INPUT_JOYSTICK`, `ID_INPUT_KEYBOARD`, `ID_INPUT_ACCELEROMETER`,
    /// `ID_INPUT_TOUCHPAD`.
    pub joystick: bool,
    pub keyboard: bool,
    pub accelerometer: bool,
    pub touchpad: bool,
}

/// What `node` counts as, if anything.
pub(crate) fn classify(node: &NodeInfo) -> Option<Kind> {
    if node.seat.as_deref().unwrap_or("seat0") != "seat0" {
        return None;
    }
    match node.tag.as_deref() {
        Some("keyboard") => return Some(Kind::Keyboard),
        Some("gamepad") => return Some(Kind::Gamepad),
        Some("none") => return None,
        // Unknown values are logged by the source, and guessed past.
        _ => {}
    }
    if is_emulated(node) {
        return None;
    }
    if !matches!(node.bustype, Bus::USB | Bus::BLUETOOTH) {
        return None;
    }
    if is_pads(node) {
        return Some(Kind::Gamepad);
    }
    if node.keyboard {
        return Some(Kind::Keyboard);
    }
    None
}

/// The node with a pad's buttons, not its motion sensors' or touchpad's.
fn is_pads(node: &NodeInfo) -> bool {
    node.joystick && !node.accelerometer && !node.touchpad
}

/// Made by a program: with uinput, or with uhid, which Bluetooth LE devices
/// come by too, but no USB one.
fn is_emulated(node: &NodeInfo) -> bool {
    node.syspath.contains("/devices/virtual/input/")
        || node.bustype == Bus::USB && node.syspath.contains("/devices/virtual/")
}

/// A pad that InputPlumber gives the apps, by how its buttons are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Emulated {
    /// An Xbox pad, which it makes itself, on its own codes.
    Xbox,
    /// Any other, on the codes of the kernel's driver for it.
    Other,
}

/// The Xbox pads InputPlumber makes, all of version 1 (`target/xpad.rs`).
/// Steam's virtual pad has nearly the name of the first, but Valve's ids.
const XBOX: [(u16, &str); 3] = [
    (0x028e, "Microsoft X-Box 360 pad"),
    (0x0b00, "Microsoft X-Box One Elite 2 pad"),
    (0x0b12, "Microsoft Xbox Series S|X Controller"),
];

/// Whether `node` is a pad InputPlumber gives the apps. One with a tag is what
/// that says instead.
pub(crate) fn emulated_pad(node: &NodeInfo) -> Option<Emulated> {
    let ours = node.seat.as_deref().unwrap_or("seat0") == "seat0" && node.tag.is_none();
    if !ours || !is_pads(node) || !is_emulated(node) {
        return None;
    }
    if !node.syspath.contains("/devices/virtual/input/") {
        return Some(Emulated::Other);
    }
    let xbox = node.vendor == 0x045e && XBOX.contains(&(node.product, node.name.as_str()));
    xbox.then_some(Emulated::Xbox)
}

/// What one physical device's nodes share: the USB device; else the
/// Bluetooth address (with the ids, as some devices leave it blank or
/// share one); else the HID device.
pub(crate) fn physical_key(node: &NodeInfo) -> String {
    if let Some(usb) = &node.usb_device {
        return usb.clone();
    }
    if !node.uniq.is_empty() {
        return format!(
            "uniq:{:04x}:{:04x}:{:04x}:{}",
            node.bustype, node.vendor, node.product, node.uniq
        );
    }
    node.parent.clone().unwrap_or_else(|| node.syspath.clone())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A USB keyboard's first interface, as this host's GIGABYTE keyboard.
    pub(crate) fn usb_keyboard(event: u32, interface: u32) -> NodeInfo {
        let usb = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-11";
        NodeInfo {
            syspath: format!(
                "{usb}/1-11:1.{interface}/0003:1044:7A39.000{interface}/input/input{event}/event{event}"
            ),
            devnode: Some(format!("/dev/input/event{event}")),
            name: "GIGABYTE USB-HID Keyboard".into(),
            bustype: Bus::USB,
            vendor: 0x1044,
            product: 0x7a39,
            usb_device: Some(usb.into()),
            parent: Some(format!(
                "{usb}/1-11:1.{interface}/0003:1044:7A39.000{interface}"
            )),
            keyboard: true,
            ..NodeInfo::default()
        }
    }

    /// One of a Bluetooth DualShock 4's three nodes.
    pub(crate) fn bt_pad(
        event: u32,
        joystick: bool,
        accelerometer: bool,
        touchpad: bool,
    ) -> NodeInfo {
        let hid = "/sys/devices/virtual/misc/uhid/0005:054C:09CC.0007";
        NodeInfo {
            syspath: format!("{hid}/input/input{event}/event{event}"),
            devnode: Some(format!("/dev/input/event{event}")),
            name: "Wireless Controller".into(),
            bustype: Bus::BLUETOOTH,
            vendor: 0x054c,
            product: 0x09cc,
            uniq: "a4:ae:12:00:00:01".into(),
            parent: Some(hid.into()),
            joystick,
            accelerometer,
            touchpad,
            ..NodeInfo::default()
        }
    }

    #[test]
    fn a_usb_keyboard_is_a_keyboard() {
        assert_eq!(classify(&usb_keyboard(18, 0)), Some(Kind::Keyboard));
    }

    #[test]
    fn a_built_in_keyboard_is_not_tracked() {
        let node = NodeInfo {
            syspath: "/sys/devices/platform/i8042/serio0/input/input5/event5".into(),
            bustype: 0x11,
            keyboard: true,
            ..NodeInfo::default()
        };
        assert_eq!(classify(&node), None);
    }

    #[test]
    fn only_a_pads_joystick_node_is_a_gamepad() {
        assert_eq!(
            classify(&bt_pad(20, true, false, false)),
            Some(Kind::Gamepad)
        );
        assert_eq!(classify(&bt_pad(21, true, true, false)), None);
        assert_eq!(classify(&bt_pad(22, true, false, true)), None);
    }

    #[test]
    fn a_bluetooth_le_device_under_uhid_counts() {
        // uhid's devices sit under /devices/virtual/misc, not .../input.
        let pad = bt_pad(20, true, false, false);
        assert!(pad.syspath.starts_with("/sys/devices/virtual/misc/uhid/"));
        assert_eq!(classify(&pad), Some(Kind::Gamepad));
    }

    #[test]
    fn a_uinput_device_does_not_count_untagged() {
        let mut node = usb_keyboard(30, 0);
        node.syspath = "/sys/devices/virtual/input/input30/event30".into();
        node.usb_device = None;
        assert_eq!(classify(&node), None);
        node.tag = Some("gamepad".into());
        assert_eq!(classify(&node), Some(Kind::Gamepad));
    }

    /// InputPlumber's Xbox Elite pad.
    pub(crate) fn emulated_elite(event: u32) -> NodeInfo {
        NodeInfo {
            syspath: format!("/sys/devices/virtual/input/input{event}/event{event}"),
            devnode: Some(format!("/dev/input/event{event}")),
            name: "Microsoft X-Box One Elite 2 pad".into(),
            bustype: Bus::USB,
            vendor: 0x045e,
            product: 0x0b00,
            joystick: true,
            ..NodeInfo::default()
        }
    }

    #[test]
    fn inputplumbers_pads_are_read_but_dont_count() {
        let elite = emulated_elite(30);
        assert_eq!(classify(&elite), None);
        assert_eq!(emulated_pad(&elite), Some(Emulated::Xbox));

        // A DualSense by uhid says it is a USB one; its sensors are no pad.
        let mut dualsense = bt_pad(31, true, false, false);
        dualsense.bustype = Bus::USB;
        assert_eq!(classify(&dualsense), None);
        assert_eq!(emulated_pad(&dualsense), Some(Emulated::Other));
        dualsense.accelerometer = true;
        assert_eq!(emulated_pad(&dualsense), None);
    }

    #[test]
    fn no_other_pad_is_inputplumbers() {
        let mut steams = emulated_elite(30);
        (steams.vendor, steams.product) = (0x28de, 0x11ff);
        steams.name = "Microsoft X-Box 360 pad 0".into();
        assert_eq!(emulated_pad(&steams), None);
        assert_eq!(emulated_pad(&bt_pad(20, true, false, false)), None);
        let mut tagged = emulated_elite(30);
        tagged.tag = Some("none".into());
        assert_eq!(emulated_pad(&tagged), None);
    }

    #[test]
    fn the_tag_decides() {
        // A mouse's receiver says it is a keyboard; a rule says it isn't.
        let mut receiver = usb_keyboard(11, 0);
        receiver.tag = Some("none".into());
        assert_eq!(classify(&receiver), None);
        let mut on_pins = usb_keyboard(40, 0);
        on_pins.bustype = 0x19;
        on_pins.keyboard = false;
        on_pins.tag = Some("keyboard".into());
        assert_eq!(classify(&on_pins), Some(Kind::Keyboard));
        let mut odd = usb_keyboard(41, 0);
        odd.tag = Some("sometimes".into());
        assert_eq!(classify(&odd), Some(Kind::Keyboard));
    }

    #[test]
    fn another_seats_node_is_never_ours() {
        let mut node = usb_keyboard(18, 0);
        node.seat = Some("seat1".into());
        node.tag = Some("keyboard".into());
        assert_eq!(classify(&node), None);
        node.seat = Some("seat0".into());
        assert_eq!(classify(&node), Some(Kind::Keyboard));
    }

    #[test]
    fn a_devices_nodes_share_a_key() {
        assert_eq!(
            physical_key(&usb_keyboard(18, 0)),
            physical_key(&usb_keyboard(23, 2))
        );
        assert_eq!(
            physical_key(&bt_pad(20, true, false, false)),
            physical_key(&bt_pad(21, true, true, false))
        );
        assert_ne!(
            physical_key(&usb_keyboard(18, 0)),
            physical_key(&bt_pad(20, true, false, false))
        );
    }

    #[test]
    fn without_usb_or_address_the_hid_device_groups() {
        let mut node = bt_pad(20, true, false, false);
        node.uniq.clear();
        assert_eq!(
            physical_key(&node),
            "/sys/devices/virtual/misc/uhid/0005:054C:09CC.0007"
        );
    }
}
