//! Input nodes from udev: the ones there now, and the ones that come, go
//! or change, on libudev's monitor socket, polled on the ring.
//!
//! The monitor listens before the scan, so nothing comes between unseen;
//! what both report is added once. An overrun socket (`POLLERR`, events
//! lost) is followed by a rescan.

use std::io;
use std::os::fd::AsFd;

use crate::classify::{NodeInfo, TAG};

pub(crate) struct Source {
    socket: udev::MonitorSocket,
}

/// What became of a node.
pub(crate) enum Seen {
    /// Added or changed: what it is now.
    Present(NodeInfo),
    Removed(String),
}

impl Source {
    pub(crate) fn new() -> io::Result<Self> {
        let socket = udev::MonitorBuilder::new()?
            .match_subsystem("input")?
            .listen()?;
        Ok(Source { socket })
    }

    pub(crate) fn fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.socket.as_fd()
    }

    /// Every initialized evdev node there now.
    pub(crate) fn scan(&self) -> io::Result<Vec<NodeInfo>> {
        let mut enumerator = udev::Enumerator::new()?;
        enumerator.match_subsystem("input")?;
        enumerator.match_sysname("event*")?;
        enumerator.match_is_initialized()?;
        Ok(enumerator
            .scan_devices()?
            .filter_map(|d| info(&d))
            .collect())
    }

    /// What the monitor has heard since last asked.
    pub(crate) fn receive(&self) -> Vec<Seen> {
        self.socket
            .iter()
            .filter(|e| e.sysname().to_string_lossy().starts_with("event"))
            .filter_map(|e| match e.event_type() {
                udev::EventType::Remove => {
                    Some(Seen::Removed(e.syspath().to_string_lossy().into_owned()))
                }
                udev::EventType::Add | udev::EventType::Change => info(&e).map(Seen::Present),
                _ => None,
            })
            .collect()
    }
}

/// What udev says about an evdev node.
fn info(dev: &udev::Device) -> Option<NodeInfo> {
    let property = |key: &str| {
        dev.property_value(key)
            .map(|v| v.to_string_lossy().into_owned())
    };
    let flag = |key: &str| property(key).as_deref() == Some("1");
    // The event node's parent is its input device, which has the ids.
    let input = dev.parent()?;
    let attribute = |key: &str| {
        input
            .attribute_value(key)
            .map(|v| v.to_string_lossy().trim().to_owned())
            .unwrap_or_default()
    };
    let hex = |key: &str| u16::from_str_radix(&attribute(key), 16).unwrap_or(0);
    let tag = property(TAG);
    if let Some(tag) = &tag
        && !matches!(tag.as_str(), "keyboard" | "gamepad" | "none")
    {
        tracing::warn!(syspath = ?dev.syspath(), tag, "input-devices: unknown {TAG}, ignored");
    }
    Some(NodeInfo {
        syspath: dev.syspath().to_string_lossy().into_owned(),
        devnode: dev.devnode().map(|p| p.to_string_lossy().into_owned()),
        name: attribute("name"),
        bustype: hex("id/bustype"),
        vendor: hex("id/vendor"),
        product: hex("id/product"),
        uniq: attribute("uniq"),
        usb_device: dev
            .parent_with_subsystem_devtype("usb", "usb_device")
            .ok()
            .flatten()
            .map(|d| d.syspath().to_string_lossy().into_owned()),
        parent: input
            .parent()
            .map(|d| d.syspath().to_string_lossy().into_owned()),
        seat: property("ID_SEAT"),
        tag,
        joystick: flag("ID_INPUT_JOYSTICK"),
        keyboard: flag("ID_INPUT_KEYBOARD"),
        accelerometer: flag("ID_INPUT_ACCELEROMETER"),
        touchpad: flag("ID_INPUT_TOUCHPAD"),
    })
}
