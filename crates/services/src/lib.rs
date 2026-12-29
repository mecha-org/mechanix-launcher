//! System D-Bus services shared by the launcher's screens. Each module is
//! safe to add more than once; only the first install takes effect.
pub mod activity;
pub mod bluetooth;
pub mod display;
pub mod keys;
mod logind;
pub mod mpris;
pub mod mxpowerd;
pub mod network_manager;
pub mod power;
pub mod session;
#[cfg(test)]
mod test_bus;
pub mod upower;

pub use activity::report_activity;
pub use bluetooth::{
    BluetoothConnectionChanged, BluetoothModule, BluetoothState, BluetoothStateChanged,
    BluetoothStatus, DeviceConnection, ToggleBluetooth,
};
pub use display::{
    BrightnessChanged, DisplayModule, MAX_BRIGHTNESS, MIN_BRIGHTNESS, SetBrightness,
};
pub use keys::{Key, KeyAction, grab_key, release_key};
pub use mpris::MprisModule;
pub use mxpowerd::{
    AppHold, HoldKind, KeepAwake, MxpowerdModule, PowerMenuRequested, SetKeepAwake,
};
pub use network_manager::{
    APUpdate, NetworkManagerModule, SetWifiEnabled, StateUpdate, WifiConnection,
    WifiConnectionChanged, WifiState,
};
pub use power::{LogOut, PowerModule, PowerOff, Restart, Suspend};
pub use session::{
    LockRequested, LockedHintChanged, PrepareForSleep, SessionEnded, SessionLockChanged,
    SessionModule, SleepReady, UnlockRequested,
};
pub use upower::{BatteryPercentageChanged, UpowerModule};
