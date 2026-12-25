//! Wayland-facing half of nav: spawns the windows and container nodes and
//! pushes the stack's state onto them.

mod apply;
mod input;
mod module;
mod tick;

pub use apply::{ContainerShown, is_nav_window, is_open, open_with_keyboard, set_open};
pub use module::{NavExternal, NavModule, WindowSpec, nav_window};
