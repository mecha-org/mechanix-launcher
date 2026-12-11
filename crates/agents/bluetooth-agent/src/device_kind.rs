//! The kind of a Bluetooth device, for its icon: read from bluetoothd's
//! `Icon` (a freedesktop icon name). Used by the pairing dialog, and by
//! the OBEX agent for the device sending a file.

/// The kind of device, for its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Phone,
    Laptop,
    Headphones,
    Speaker,
    Keyboard,
    Mouse,
    GameController,
    Pen,
    Display,
    Camera,
    Printer,
}

impl DeviceKind {
    /// Every kind, each at its own index (`kind as usize`): to load their
    /// icons into an array.
    pub const ALL: [DeviceKind; 11] = [
        DeviceKind::Phone,
        DeviceKind::Laptop,
        DeviceKind::Headphones,
        DeviceKind::Speaker,
        DeviceKind::Keyboard,
        DeviceKind::Mouse,
        DeviceKind::GameController,
        DeviceKind::Pen,
        DeviceKind::Display,
        DeviceKind::Camera,
        DeviceKind::Printer,
    ];

    /// The kind by bluetoothd's `Icon`; `None` for one without its own
    /// icon.
    pub fn from_icon(icon: &str) -> Option<DeviceKind> {
        Some(match icon {
            "phone" => DeviceKind::Phone,
            "computer" => DeviceKind::Laptop,
            "audio-headset" | "audio-headphones" => DeviceKind::Headphones,
            "audio-card" | "multimedia-player" => DeviceKind::Speaker,
            "input-keyboard" => DeviceKind::Keyboard,
            "input-mouse" => DeviceKind::Mouse,
            "input-gaming" => DeviceKind::GameController,
            "input-tablet" => DeviceKind::Pen,
            "video-display" | "camera-video" => DeviceKind::Display,
            "camera-photo" => DeviceKind::Camera,
            "printer" => DeviceKind::Printer,
            _ => return None,
        })
    }

    /// Its icon.
    pub fn svg(self) -> &'static [u8] {
        use assets::icons::devices::*;
        match self {
            DeviceKind::Phone => PHONE,
            DeviceKind::Laptop => LAPTOP,
            DeviceKind::Headphones => HEADPHONES,
            DeviceKind::Speaker => SPEAKER,
            DeviceKind::Keyboard => KEYBOARD,
            DeviceKind::Mouse => MOUSE,
            DeviceKind::GameController => GAME_CONTROLLER,
            DeviceKind::Pen => PEN,
            DeviceKind::Display => DISPLAY,
            DeviceKind::Camera => CAMERA,
            DeviceKind::Printer => PRINTER,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_are_known_by_their_icon_name() {
        assert_eq!(DeviceKind::from_icon("phone"), Some(DeviceKind::Phone));
        assert_eq!(
            DeviceKind::from_icon("audio-headphones"),
            Some(DeviceKind::Headphones)
        );
        assert_eq!(
            DeviceKind::from_icon("audio-headset"),
            Some(DeviceKind::Headphones)
        );
        assert_eq!(
            DeviceKind::from_icon("input-keyboard"),
            Some(DeviceKind::Keyboard)
        );
        assert_eq!(DeviceKind::from_icon("modem"), None);
        assert_eq!(DeviceKind::from_icon(""), None);
    }

    #[test]
    fn each_kind_has_its_place_in_all() {
        for (i, kind) in DeviceKind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, i);
        }
    }
}
