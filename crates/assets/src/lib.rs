//! Fonts and icons shared by more than one launcher crate, embedded once so
//! every consumer draws from the same file.

pub mod fonts {
    pub const GEIST_MONO: &[u8] = include_bytes!("../fonts/GeistMono-Regular.ttf");
    pub const GEIST_MONO_LIGHT: &[u8] = include_bytes!("../fonts/GeistMono-Light.ttf");
    /// For `<b>` in notification bodies.
    pub const GEIST_MONO_BOLD: &[u8] = include_bytes!("../fonts/GeistMono-Bold.ttf");
}

pub mod icons {
    pub const AIRPLANE: &[u8] = include_bytes!("../icons/airplane.svg");
    pub const APP: &[u8] = include_bytes!("../icons/app.svg");
    /// Notifications; the empty notifications state.
    pub const BELL: &[u8] = include_bytes!("../icons/bell.svg");
    /// Go on: send what was typed.
    pub const ARROW_RIGHT: &[u8] = include_bytes!("../icons/arrow-right.svg");
    pub const SEARCH: &[u8] = include_bytes!("../icons/magnifying-glass.svg");
    pub const CLEAR: &[u8] = include_bytes!("../icons/x.svg");
    pub const CHECK: &[u8] = include_bytes!("../icons/check.svg");
    /// A radio ring with a filled centre dot: the picker row that is picked.
    pub const RADIO: &[u8] = include_bytes!("../icons/radio.svg");
    /// An empty radio ring: a picker row that is not picked.
    pub const RADIO_UNSELECTED: &[u8] = include_bytes!("../icons/radio-unselected.svg");
    pub const BACKSPACE: &[u8] = include_bytes!("../icons/backspace.svg");
    pub const ENTER: &[u8] = include_bytes!("../icons/enter.svg");
    /// Show a password as typed, and hide it again.
    pub const EYE: &[u8] = include_bytes!("../icons/eye.svg");
    pub const EYE_SLASH: &[u8] = include_bytes!("../icons/eye-slash.svg");
    pub const WARNING: &[u8] = include_bytes!("../icons/warning-circle.svg");
    pub const POWER: &[u8] = include_bytes!("../icons/power.svg");
    /// Up: swipe up.
    pub const ARROW_UP: &[u8] = include_bytes!("../icons/arrow-up.svg");
    /// A padlock: the lock screen.
    pub const LOCK: &[u8] = include_bytes!("../icons/lock.svg");
    /// A person silhouette: user account picker.
    pub const USER: &[u8] = include_bytes!("../icons/user.svg");
    /// A desktop display: session picker.
    pub const DESKTOP: &[u8] = include_bytes!("../icons/desktop.svg");
    /// What "Open with" opens: an image, any other file, or a link.
    pub const IMAGE: &[u8] = include_bytes!("../icons/image.svg");
    pub const FILE: &[u8] = include_bytes!("../icons/file.svg");
    pub const LINK: &[u8] = include_bytes!("../icons/link.svg");
    /// Force close: end an app's processes.
    pub const SKULL: &[u8] = include_bytes!("../icons/skull.svg");
    /// Turning arrows: rotation, and restart.
    pub const ROTATE: &[u8] = include_bytes!("../icons/rotate.svg");
    /// A circling arrow: restart.
    pub const REBOOT: &[u8] = include_bytes!("../icons/reboot.svg");
    /// Slide this way: the power menu's rows.
    pub const RIGHT_ARROW: &[u8] = include_bytes!("../icons/rightarrow.svg");
    /// A door bracket with an arrow leaving it: log out.
    pub const SIGN_OUT: &[u8] = include_bytes!("../icons/sign-out.svg");
    /// The Comet wheel, traced from the boot splash.
    pub const COMET_LOGO: &[u8] = include_bytes!("../icons/comet-logo.svg");

    pub mod wifi {
        pub const HIGH: &[u8] = include_bytes!("../icons/wifi/wifi-high.svg");
        pub const MEDIUM: &[u8] = include_bytes!("../icons/wifi/wifi-medium.svg");
        pub const LOW: &[u8] = include_bytes!("../icons/wifi/wifi-low.svg");
        pub const NONE: &[u8] = include_bytes!("../icons/wifi/wifi-none.svg");
        pub const CONNECTING: &[u8] = include_bytes!("../icons/wifi/wifi-connecting.svg");
        pub const SLASH: &[u8] = include_bytes!("../icons/wifi/wifi-slash.svg");
        pub const X: &[u8] = include_bytes!("../icons/wifi/wifi-x.svg");
    }

    pub mod bluetooth {
        pub const DEFAULT: &[u8] = include_bytes!("../icons/bluetooth/bluetooth.svg");
        pub const CONNECTED: &[u8] = include_bytes!("../icons/bluetooth/bluetooth-connected.svg");
        pub const SLASH: &[u8] = include_bytes!("../icons/bluetooth/bluetooth-slash.svg");
        pub const X: &[u8] = include_bytes!("../icons/bluetooth/bluetooth-x.svg");
    }

    pub mod cellular {
        pub const FULL: &[u8] = include_bytes!("../icons/cellular/cell-signal-full.svg");
        pub const HIGH: &[u8] = include_bytes!("../icons/cellular/cell-signal-high.svg");
        pub const MEDIUM: &[u8] = include_bytes!("../icons/cellular/cell-signal-medium.svg");
        pub const LOW: &[u8] = include_bytes!("../icons/cellular/cell-signal-low.svg");
        pub const NONE: &[u8] = include_bytes!("../icons/cellular/cell-signal-none.svg");
        pub const SLASH: &[u8] = include_bytes!("../icons/cellular/cell-signal-slash.svg");
        pub const X: &[u8] = include_bytes!("../icons/cellular/cell-signal-x.svg");
    }

    /// Output volume: loud, quiet, muted.
    pub mod speaker {
        pub const HIGH: &[u8] = include_bytes!("../icons/speaker/speaker-high.svg");
        pub const LOW: &[u8] = include_bytes!("../icons/speaker/speaker-low.svg");
        pub const MUTE: &[u8] = include_bytes!("../icons/speaker/speaker-mute.svg");
    }

    /// Kinds of device, e.g. a Bluetooth device's.
    pub mod devices {
        pub const PHONE: &[u8] = include_bytes!("../icons/devices/device-mobile.svg");
        pub const LAPTOP: &[u8] = include_bytes!("../icons/devices/laptop.svg");
        pub const HEADPHONES: &[u8] = include_bytes!("../icons/devices/headphones.svg");
        pub const SPEAKER: &[u8] = include_bytes!("../icons/devices/speaker-hifi.svg");
        pub const KEYBOARD: &[u8] = include_bytes!("../icons/devices/keyboard.svg");
        pub const MOUSE: &[u8] = include_bytes!("../icons/devices/mouse.svg");
        pub const GAME_CONTROLLER: &[u8] = include_bytes!("../icons/devices/game-controller.svg");
        pub const PEN: &[u8] = include_bytes!("../icons/devices/pen-nib.svg");
        pub const DISPLAY: &[u8] = include_bytes!("../icons/devices/television.svg");
        pub const CAMERA: &[u8] = include_bytes!("../icons/devices/camera.svg");
        pub const PRINTER: &[u8] = include_bytes!("../icons/devices/printer.svg");
    }
}
