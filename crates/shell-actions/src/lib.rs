//! What the shell can be asked to do, whatever asks: a keyboard shortcut, a
//! gamepad button, a screen.
//!
//! - A source signals a [`ShellAction`]; the host, which owns the screens,
//!   carries it out. Neither knows the other.
//! - [`ShortcutsModule`] is the keyboard's source: global shortcuts, grabbed
//!   from the compositor as the `org.mechanix.shortcuts` settings say (see
//!   `schemas/`) and again whenever they change.
//! - [`GamepadModule`] is the gamepad's: chords with Guide for actions, by
//!   the same settings, `NavIntent`s in the shell's own windows, and
//!   `KeysIntent`s while the on-screen keyboard has the pad. It also passes
//!   on which pad the apps should see, from `org.mechanix.gamepad`.

mod emulated_pad;
mod gamepad;
mod settings;
mod shortcuts;

use mecha_wayland::prelude::Signal;

pub use gamepad::GamepadModule;
pub use shortcuts::ShortcutsModule;

/// One thing to ask of the shell. Those that open a screen close it again
/// if it is what shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellAction {
    Home,
    /// Close the topmost shell screen; nothing on home or over an app.
    Back,
    Recents,
    Drawer,
    Notifications,
    QuickSettings,
    /// Show or hide the on-screen keyboard.
    Keyboard,
    /// Close the app that shows.
    CloseApp,
}
impl Signal for ShellAction {}

impl ShellAction {
    pub const ALL: [ShellAction; 8] = [
        ShellAction::Home,
        ShellAction::Back,
        ShellAction::Recents,
        ShellAction::Drawer,
        ShellAction::Notifications,
        ShellAction::QuickSettings,
        ShellAction::Keyboard,
        ShellAction::CloseApp,
    ];
}
