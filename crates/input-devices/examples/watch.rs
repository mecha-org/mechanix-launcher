//! Log devices as they come and go, and gamepad buttons and axes, until
//! killed:
//! `RUST_LOG=debug cargo run -p input-devices --example watch`.

use app::prelude::*;
use input_devices::{
    DeviceAttached, DeviceDetached, GamepadAxis, GamepadButton, InputDevices, InputDevicesModule,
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
        .add_module(InputDevicesModule)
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
        .system(|_: &mut App, e: &GamepadAxis| println!("{e:?}"));
    app.run()
}
