//! Log devices as they come and go, and gamepad buttons and axes, until
//! killed:
//! `RUST_LOG=debug cargo run -p input-devices --example watch`.
//!
//! With InputPlumber running, its pads come through it. Arguments then stand
//! in for the shell: `shell` keeps the pads from the apps, `dualsense` or
//! `xbox-elite` is what the apps see.

use app::prelude::*;
use dbus::prelude::*;
use input_devices::{
    DeviceAttached, DeviceDetached, EmulatedPad, GamepadAxis, GamepadButton, GamepadLost,
    GamepadRoute, InputDevices, InputDevicesModule, InputPlumberModule,
};
use ring::prelude::*;

fn main() -> std::process::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let mut app = App::new();
    app.add_module(RingModule::default())
        .add_module(DBusModule::new().system())
        .add_module(InputDevicesModule)
        .add_module(InputPlumberModule)
        .system(|app: &mut App, _: &OnChanged<InputDevices>| {
            for e in app.resource::<InputDevices>().iter() {
                println!(
                    "now: {} {:?} {:?}",
                    e.id,
                    e.name,
                    e.nodes.iter().map(|n| n.kind).collect::<Vec<_>>()
                );
            }
        })
        .system(|_: &mut App, e: &DeviceAttached| {
            println!("attached: {} {:?}", e.device.name, e.kind)
        })
        .system(|_: &mut App, e: &DeviceDetached| {
            println!("detached: {} {:?}", e.device.name, e.kind)
        })
        .system(|_: &mut App, e: &GamepadButton| println!("{e:?}"))
        .system(|_: &mut App, e: &GamepadAxis| println!("{e:?}"))
        .system(|_: &mut App, e: &GamepadLost| println!("{e:?}"));
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "shell" => *app.resource_mut::<GamepadRoute>() = GamepadRoute::Shell,
            "xbox-elite" => *app.resource_mut::<EmulatedPad>() = EmulatedPad::XboxElite,
            "dualsense" => *app.resource_mut::<EmulatedPad>() = EmulatedPad::DualSense,
            _ => eprintln!("not known: {arg}"),
        }
    }
    app.run()
}
