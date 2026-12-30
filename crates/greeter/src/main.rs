//! Mechanix's greetd greeter: the lock screen, logging in.
//!
//! greetd runs it as its `default_session`, as the `greetd` user, through
//! `mechanix-greeter-session`, which starts the compositor and this as
//! user units. It is the shell's lock screen (`lockscreen::GreeterModule`),
//! with the status bar and the keyboard it shows while locked, and no
//! other shell: the password logs in through greetd, which then starts
//! the chosen session in place of the greeter's. A gamepad works it as it
//! does the lock screen; the shell's actions do nothing here.
//!
//! Who can log in and into what is read from the system (see `login`);
//! the last choices are kept in the greeter's state directory.

mod login;

use ::status_bar::StatusBarModule;
use input_devices::InputPlumberModule;
use keyboard::KeyboardModule;
use lockscreen::GreeterModule;
use mecha_pulseaudio::{PulseAudioModule, VolumeControlModule};
use mecha_wayland::mechanix_widgets::prelude::{Clock, ClockTick};
use mecha_wayland::prelude::*;
use osd::{OsdModule, VolumeKeysModule};
use power_menu::PowerMenuModule;
use services::{PrepareForSleep, SessionModule};
use shell_actions::GamepadModule;

fn main() -> std::process::ExitCode {
    // greetd's auth worker relays the login and exits; it never gets past
    // this.
    lockscreen::run_worker_if_asked();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let (accounts, sessions) = match login::accounts().and_then(|a| Ok((a, login::sessions()?))) {
        Ok(found) => found,
        Err(e) => {
            tracing::error!("nothing to log in to: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    tracing::info!(
        accounts = accounts.len(),
        sessions = sessions.len(),
        "greeting"
    );
    let greeter = GreeterModule {
        accounts,
        sessions,
        state: login::state_file(),
    };

    let mut app = lockscreen::base_app();
    app.add_module(ConfigModule::new().app("org.mechanix.greeter"))
        .add_module(PulseAudioModule)
        .add_module(VolumeControlModule);
    app.add_module(
        WaylandModule::new()
            .bind::<WlCompositor>()
            .bind::<ZwpLinuxDmabufV1>()
            .bind::<XdgWmBase>()
            .bind::<WlSeat>()
            .bind::<ZwlrLayerShellV1>(),
    );
    app.add_module(VolumeKeysModule).add_module(TextInputModule);
    app.add_module(PresentationModule {
        app_id: "mechanix.greeter".into(),
        budget: lockscreen::BUDGET,
    });

    // The bar waits off screen until the lock takes it in; built before
    // its module, so it hears the first battery reading.
    let root = app.root();
    app.spawn(root, ::status_bar::status_bar());
    app.add_module(StatusBarModule)
        // No bottom-edge strip under the keys: there is no shell to swipe.
        .add_module(KeyboardModule { bottom_gap: 0.0 })
        // The lock takes the OSD in from its layer window, as the bar
        // and the keys.
        .add_module(OsdModule)
        // No Log Out row: no session is logged in to leave.
        .add_module(PowerMenuModule { logout: false })
        .add_module(SessionModule)
        // What the buttons do is the schema's, or the admin's: the user
        // who will log in isn't known yet.
        .add_module(InputPlumberModule)
        .add_module(GamepadModule)
        .add_module(greeter);

    // A clock's timer does not run while the system sleeps: tick them all
    // when it wakes, so the greeter's time and date are right at once.
    app.system(|app: &mut App, e: &PrepareForSleep| {
        if e.0 {
            return;
        }
        let clocks: Vec<NodeId> = app.widgets::<Clock>().map(|(id, _)| id).collect();
        for clock in clocks {
            app.emit(ClockTick, clock);
        }
    });

    app.run()
}
