//! The gamepad that apps see, `org.mechanix.gamepad`'s `emulated_pad`:
//! passed on to `input-devices` as [`EmulatedPad`].

use input_devices::EmulatedPad;
use mecha_wayland::config::mxconfig::{self, Event};
use mecha_wayland::prelude::*;

mxconfig::client!("schemas/org.mechanix.gamepad.toml");

pub(crate) fn install(app: &mut App) {
    app.init_resource::<EmulatedPad>().system(on_settings);
    app.resource_mut::<Config>().request::<GamepadSettings>();
}

fn on_settings(app: &mut App, ConfigEvent(event): &ConfigEvent<GamepadSettings>) {
    let asked = match event {
        Event::Opened(settings) => settings.emulated_pad(),
        Event::Changed(_) => app.resource::<Client<GamepadSettings>>().0.emulated_pad(),
        Event::OpenFailed(error) => {
            tracing::warn!("the gamepad's settings: {error}");
            return;
        }
        Event::Diagnosed(problems) => {
            for problem in problems {
                tracing::warn!("the gamepad's settings: {problem}");
            }
            return;
        }
        _ => return,
    };
    let pad = match asked {
        gamepad_settings::EmulatedPad::XboxElite => EmulatedPad::XboxElite,
        gamepad_settings::EmulatedPad::Dualsense => EmulatedPad::DualSense,
    };
    if *app.resource::<EmulatedPad>() != pad {
        *app.resource_mut::<EmulatedPad>() = pad;
    }
}

#[cfg(test)]
mod tests {
    use mxconfig::Source;
    use mxconfig::host::Roots;
    use wayland::fake::Fake;

    use super::*;

    #[test]
    fn the_setting_reaches_input_devices() {
        let dir = std::env::temp_dir().join(format!("shell-emulated-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let at = dir.join("user/mechanix/gamepad");
        std::fs::create_dir_all(&at).unwrap();
        let write = |text| std::fs::write(at.join("config.toml"), text).unwrap();
        write("");
        let source = Source::with_roots(Roots {
            schema_dirs: vec![],
            vendor_dir: None,
            admin_dir: None,
            user_dir: Some(dir.join("user")),
            lock_dir: Some(dir.join("run")),
            manifest_dir: None,
            serving: None,
        });
        let mut f = Fake::new(&[], |m| m);
        f.app.add_module(ConfigModule::new().with_source(source));
        install(&mut f.app);
        let read = |f: &mut Fake| {
            Ring::turn(&mut f.app);
            f.app.tick();
            *f.app.resource::<EmulatedPad>()
        };
        assert_eq!(read(&mut f), EmulatedPad::XboxElite);
        write("emulated_pad = \"dualsense\"\n");
        assert_eq!(read(&mut f), EmulatedPad::DualSense);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
