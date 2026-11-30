//! The screen's power: every output on or off, through
//! wlr-output-power-management.
//!
//! - Each output gets a power control as it appears. The compositor reports
//!   its mode at once and on every change, whoever made it, so the screen is
//!   off exactly when every output says so.
//! - The screen's [`Power`] follows the compositor's reports and what was
//!   asked of it. Asked off, it counts as off at once: a power key pressed
//!   before the compositor answers wakes it, rather than counting as a
//!   press on a screen that is on. Each change the compositor reports goes
//!   out as [`ScreenPowered`].
//! - With every output off, the compositor delivers no input and counts
//!   none as activity, so nothing but the power key ([`crate::power`])
//!   turns them back on.
//! - Waking from sleep turns them on: the key press that wakes the system
//!   never reaches userspace.
//!
//! Without the global, the screen is always on.

use mecha_wayland::prelude::*;
use services::PrepareForSleep;

/// The screen went on (`true`) or off, as the compositor reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScreenPowered(pub bool);
impl Signal for ScreenPowered {}

/// The screen's power: what the compositor last reported, and whether the
/// other was asked for since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Power {
    On,
    /// Asked off; the compositor still reports it on.
    TurningOff,
    Off,
    /// Asked on; the compositor still reports it off.
    TurningOn,
}

impl Power {
    /// What the compositor last reported.
    fn reported_off(self) -> bool {
        matches!(self, Power::Off | Power::TurningOn)
    }

    /// The compositor reports every output off, or not. A report against
    /// what was asked was sent before the ask, and the ask stands.
    fn report(self, off: bool) -> Power {
        match (self, off) {
            (Power::TurningOn, true) | (Power::TurningOff, false) => self,
            (_, true) => Power::Off,
            (_, false) => Power::On,
        }
    }

    /// Asked off (`true`) or on.
    fn ask(self, off: bool) -> Power {
        match (self, off) {
            (Power::Off, true) => Power::Off,
            (_, true) => Power::TurningOff,
            (Power::On, false) => Power::On,
            (_, false) => Power::TurningOn,
        }
    }
}

struct Screen {
    manager: Option<ZwlrOutputPowerManagerV1>,
    controls: Vec<Control>,
    power: Power,
}
impl Resource for Screen {}

struct Control {
    output: WlOutput,
    power: ZwlrOutputPowerV1,
    /// The output's mode, once the compositor said.
    mode: Option<ZwlrOutputPowerV1Mode>,
}

pub(crate) fn install(app: &mut App) {
    let manager = {
        let (globals, mut wl) = app.query::<(Res<Globals>, ResMut<Wayland>)>();
        globals.bind_if_offered::<ZwlrOutputPowerManagerV1>(&mut wl, 1)
    };
    if manager.is_none() {
        tracing::warn!("no zwlr_output_power_manager_v1: the screen never turns off");
    }
    app.insert_resource(Screen {
        manager,
        controls: Vec::new(),
        power: Power::On,
    });
    let outputs: Vec<WlOutput> = app.resource::<Outputs>().iter().collect();
    for o in outputs {
        add(app, o);
    }
    app.system(|app, e: &OutputAdded| add(app, e.0))
        .system(on_output_removed)
        .system(on_power)
        .system(|app, e: &PrepareForSleep| {
            if !e.0 {
                turn_on(app);
            }
        });
}

/// Whether the screen is off, or asked to be.
pub(crate) fn is_off(app: &App) -> bool {
    matches!(
        app.resource::<Screen>().power,
        Power::Off | Power::TurningOff
    )
}

/// Turn every output off.
pub(crate) fn turn_off(app: &mut App) {
    set(app, true);
}

/// Turn every output on.
pub(crate) fn turn_on(app: &mut App) {
    set(app, false);
}

fn set(app: &mut App, off: bool) {
    if app.resource::<Screen>().manager.is_none() {
        return;
    }
    // A control the compositor gave up on is made again.
    let missing: Vec<WlOutput> = {
        let screen = app.resource::<Screen>();
        app.resource::<Outputs>()
            .iter()
            .filter(|o| !screen.controls.iter().any(|c| c.output == *o))
            .collect()
    };
    for o in missing {
        add(app, o);
    }
    let mode = if off {
        ZwlrOutputPowerV1Mode::Off
    } else {
        ZwlrOutputPowerV1Mode::On
    };
    let (mut screen, mut wl) = app.query::<(ResMut<Screen>, ResMut<Wayland>)>();
    for c in &screen.controls {
        c.power.set_mode(&mut wl, mode);
    }
    screen.power = screen.power.ask(off);
}

fn add(app: &mut App, output: WlOutput) {
    let (mut screen, mut wl) = app.query::<(ResMut<Screen>, ResMut<Wayland>)>();
    let Some(manager) = screen.manager else {
        return;
    };
    let power = manager.get_output_power(&mut wl, output);
    screen.controls.push(Control {
        output,
        power,
        mode: None,
    });
}

fn on_output_removed(app: &mut App, e: &OutputRemoved) {
    {
        let (mut screen, mut wl) = app.query::<(ResMut<Screen>, ResMut<Wayland>)>();
        if let Some(i) = screen.controls.iter().position(|c| c.output == e.0) {
            screen.controls.remove(i).power.destroy(&mut wl);
        }
    }
    report(app);
}

fn on_power(app: &mut App, e: &ZwlrOutputPowerV1Event) {
    {
        let (mut screen, mut wl) = app.query::<(ResMut<Screen>, ResMut<Wayland>)>();
        match e {
            ZwlrOutputPowerV1Event::Mode { output_power, mode } => {
                if let Some(c) = screen
                    .controls
                    .iter_mut()
                    .find(|c| c.power == *output_power)
                {
                    c.mode = Some(*mode);
                }
            }
            // Made again by the next `set`.
            ZwlrOutputPowerV1Event::Failed { output_power } => {
                if let Some(i) = screen
                    .controls
                    .iter()
                    .position(|c| c.power == *output_power)
                {
                    screen.controls.remove(i).power.destroy(&mut wl);
                }
            }
        }
    }
    report(app);
}

/// The compositor said something: the screen is off when every output is.
/// Tell if that changed.
fn report(app: &mut App) {
    let (was, now) = {
        let mut screen = app.resource_mut::<Screen>();
        let off = !screen.controls.is_empty()
            && screen
                .controls
                .iter()
                .all(|c| c.mode == Some(ZwlrOutputPowerV1Mode::Off));
        let was = screen.power;
        screen.power = was.report(off);
        (was.reported_off(), screen.power.reported_off())
    };
    if was != now {
        app.signal(ScreenPowered(!now));
    }
}

#[cfg(test)]
mod tests {
    use super::Power::{self, *};

    #[test]
    fn an_ask_waits_for_the_compositor_to_say() {
        assert_eq!(On.ask(true), TurningOff);
        assert_eq!(TurningOff.report(false), TurningOff, "said before the ask");
        assert_eq!(TurningOff.report(true), Off);
        assert_eq!(Off.ask(false), TurningOn);
        assert_eq!(TurningOn.report(true), TurningOn, "said before the ask");
        assert_eq!(TurningOn.report(false), On);
    }

    #[test]
    fn asked_back_before_the_compositor_said() {
        // Off, then on at once: the off's report doesn't count.
        let p = On.ask(true).ask(false);
        assert_eq!(p, TurningOn);
        assert_eq!(p.report(true), TurningOn);
        assert_eq!(p.report(true).report(false), On);
    }

    #[test]
    fn what_someone_else_does_is_taken_as_said() {
        assert_eq!(On.report(true), Off);
        assert_eq!(Off.report(false), On);
        assert!(Power::Off.reported_off() && TurningOn.reported_off());
        assert!(!On.reported_off() && !TurningOff.reported_off());
    }
}
