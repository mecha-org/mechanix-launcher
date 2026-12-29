mod actions;
mod nav_gestures;

use app_drawer::AppDrawer;
use apps::{IconThemeModule, LaunchPlaceholder, RegistryModule};
use bluetooth_agent::BluetoothAgentModule;
use control_center::app_screens::AppScreen;
use control_center::{ControlCenterScreen, select_screen};
use home::HomeScreen;
use input_devices::InputDevicesModule;
use keyboard::{KeyboardModule, hide_keyboard, show_keyboard};
use keyring_prompter::KeyringPrompterModule;
use lockscreen::{LockChanged, LockSettings, LockscreenModule};
use mecha_pulseaudio::{PulseAudioModule, VolumeControlModule};
use mecha_wayland::mechanix_widgets::prelude::{Clock, ClockTick};
use mecha_wayland::prelude::*;
use nav::core::{
    AreaId, BOTTOM_EDGE, ContainerId, ExternalEvent, FADE, INSTANT, NavConfig, OnExternal,
    TOP_EDGE, container,
};
use nav::shell::{ContainerShown, NavExternal, NavModule, nav_window};
use network_agent::NetworkAgentModule;
use notifications::NotificationsModule;
use notifications::headsup::headsup_signal::NotificationsClosed;
use notifications::ongoing_dbus::module::OngoingNotificationsModule;
use obex_agent::ObexAgentModule;
use osd::OsdModule;
use polkit_agent::PolkitAgentModule;
use portal::PortalModule;
use power_menu::PowerMenuModule;
use quick_settings::QuickSettingsModule;
use running_apps::{RunningApps, RunningAppsModule};
use screen::Screen;
use services::{MprisModule, MxpowerdModule, PrepareForSleep, SessionModule};
use shell_actions::{GamepadModule, ShortcutsModule};
use status_bar::{DEFAULT_BAR_HEIGHT, StatusBarModule, StatusBarScreen};

const HOME: AreaId = AreaId("home");
const LAUNCH: AreaId = AreaId("launch-placeholder");
const RUNNING_APPS: AreaId = AreaId("running-apps");
const PANEL: AreaId = AreaId("panel");
const STATUS_BAR: AreaId = AreaId("status-bar");

const HOME_ID: ContainerId = ContainerId("home");
const DRAWER: ContainerId = ContainerId("drawer");
const PLACEHOLDER: ContainerId = ContainerId("placeholder");
const RUNNING: ContainerId = ContainerId("running");
const CONTROL_CENTER: ContainerId = ContainerId("control_center");
const STATUS: ContainerId = ContainerId("status");

/// The launcher screens that cover apps. Opening one hides the keyboard,
/// and the apps lose the keyboard focus while it shows (the app switcher
/// and the launch placeholder take it; for home, the compositor keeps it
/// off the hidden apps), so an app's text input beneath can't bring it
/// back until it closes. The control center is not one: it is a panel,
/// over the keyboard and whatever is shown, and leaves them as they are.
const COVERS: [ContainerId; 3] = [HOME_ID, PLACEHOLDER, RUNNING];

/// The session locked: nav hears it, and closes what isn't to greet the
/// unlock.
fn on_lock(app: &mut App, e: &LockChanged) {
    if e.0 {
        app.signal(NavExternal(ExternalEvent::Locked));
    }
}

/// Woken from sleep: every clock shows the time now. Their timers are
/// monotonic, which doesn't count the time asleep.
fn on_wake(app: &mut App, e: &PrepareForSleep) {
    if !e.0 {
        let clocks: Vec<NodeId> = app.widgets::<Clock>().map(|(id, _)| id).collect();
        app.emit(ClockTick, clocks);
    }
}

fn on_container_shown(app: &mut App, s: &ContainerShown) {
    // Losing the focus hides a keyboard an app's text input brought up, but
    // not one shown by hand. Hiding also clears the zone first, so the app
    // under resizes as the screen comes up.
    if s.shown && COVERS.contains(&s.id) {
        hide_keyboard(app);
    }
    // However the panel closes, the drawer goes with it.
    if !s.shown && s.id == CONTROL_CENTER {
        app.signal(NotificationsClosed);
    }
}

/// A screen laid out below the status bar, for a window that reserves no
/// zones and ignores everyone else's (exclusive zone `-1`). Such a window
/// stays the size of the output whether or not the keyboard reserves its
/// height, so opening it over an app with the keyboard up draws no frame
/// at the size the keyboard left it.
struct BelowBar<S>(S);

impl<S: Screen> Screen for BelowBar<S> {
    fn build(&self, app: &mut App, parent: NodeId) -> NodeId {
        let area = LayoutStyle::default().absolute().inset(Insets::new(
            px(DEFAULT_BAR_HEIGHT),
            px(0.0),
            px(0.0),
            px(0.0),
        ));
        let area = app.spawn(parent, div().style(area)).id();
        self.0.build(app, area)
    }
}

/// A layer role. `shell_role` tells the compositor the surface's role,
/// which decides its stacking and edge-gesture routing: `Edge` gesture zones
/// and `Bar` bars above `View` views, all above a fullscreen app.
fn role(
    layer: Layer,
    anchor: Anchor,
    exclusive_zone: i32,
    shell_role: ShellRole,
    namespace: &str,
) -> Role {
    Role::Layer(LayerRole {
        layer,
        anchor,
        exclusive_zone,
        namespace: namespace.into(),
        keyboard_interactivity: KeyboardInteractivity::None,
        shell_role: Some(shell_role),
    })
}

/// Home's role: on the bottom layer, below the apps, as layer shell keeps
/// what a shell shows when nothing covers it; over them only while it
/// shows home. Its zone ignores everyone's, and the compositor gives it the
/// keyboard while it shows home.
fn home_role() -> Role {
    Role::Layer(LayerRole {
        layer: Layer::Bottom,
        anchor: Anchor::all(),
        exclusive_zone: -1,
        namespace: "home".into(),
        keyboard_interactivity: KeyboardInteractivity::OnDemand,
        shell_role: None,
    })
}

/// A panel that pulls down from the top edge and closes on an up swipe.
fn panel(id: ContainerId, screen: impl screen::Screen) -> nav::core::ContainerSpec {
    container(id, screen)
        .open(nav_gestures::panel(), INSTANT)
        .close(nav_gestures::panel_close(), INSTANT)
        .close(OnExternal(ExternalEvent::HomeRequested), INSTANT)
        // Not where unlocking leaves you.
        .close(OnExternal(ExternalEvent::Locked), INSTANT)
}

/// Opaque space under the keyboard's keys; the bottom swipe strip sits inside it.
const KEYBOARD_BOTTOM_GAP: f32 = 20.0;

fn navigation(cfg: NavConfig, drawer: AppDrawer) -> NavModule {
    let strip = LayoutStyle::default().height(px(cfg.bottom_strip_height));
    let bar = LayoutStyle::default().height(px(DEFAULT_BAR_HEIGHT));
    let sides = Anchor::LEFT | Anchor::RIGHT;

    // Home stays open while an app it started starts: what closes it is the
    // app coming to the front, which the compositor tells (`HomeLeft`).
    let home = container(HOME_ID, BelowBar(HomeScreen))
        .open(nav_gestures::home(), FADE)
        .open(OnExternal(ExternalEvent::HomeRequested), FADE)
        .close(OnExternal(ExternalEvent::HomeLeft), INSTANT)
        .close(OnExternal(ExternalEvent::WindowOpened), INSTANT)
        .open(OnExternal(ExternalEvent::LastWindowClosed), FADE)
        // FIXME: consider giving the drawer a window of its own, stacked
        // above home's.
        .child(
            container(DRAWER, BelowBar(drawer))
                .open(nav_gestures::drawer(), INSTANT)
                .close(nav_gestures::drawer_close(), INSTANT)
                .close(nav_gestures::home(), INSTANT)
                .close(OnExternal(ExternalEvent::HomeRequested), INSTANT),
        )
        .initially_open();
    // An app starting, over home until its window comes; left like any
    // screen, while the app goes on starting. Recent apps opens over it.
    let placeholder = container(PLACEHOLDER, LaunchPlaceholder)
        .open(OnExternal(ExternalEvent::LaunchPlaceholderUp), INSTANT)
        .close(OnExternal(ExternalEvent::LaunchPlaceholderDown), INSTANT)
        .close(nav_gestures::home(), INSTANT)
        .close(OnExternal(ExternalEvent::HomeRequested), INSTANT)
        // Not where unlocking leaves you.
        .close(OnExternal(ExternalEvent::Locked), INSTANT);
    let running = container(RUNNING, BelowBar(RunningApps::new()))
        .open(nav_gestures::recents(), INSTANT)
        .close(nav_gestures::home(), INSTANT)
        .close(OnExternal(ExternalEvent::HomeRequested), INSTANT)
        .close(OnExternal(ExternalEvent::AppLaunched), INSTANT)
        // Closing the last app from here leaves nothing to show but Home.
        .close(OnExternal(ExternalEvent::LastWindowClosed), INSTANT)
        // Not where unlocking leaves you.
        .close(OnExternal(ExternalEvent::Locked), INSTANT);

    let [left_corner, right_corner] = nav_gestures::keyboard();
    NavModule::new(cfg)
        .action(left_corner, show_keyboard)
        .action(right_corner, show_keyboard)
        .action(nav_gestures::notifications(), |app| {
            select_screen(app, AppScreen::NotificationsScreen)
        })
        .action(nav_gestures::quick_settings(), |app| {
            select_screen(app, AppScreen::QuickSettingsScreen)
        })
        .window(
            nav_window(HOME, home_role(), LayoutStyle::default())
                .container(home)
                .home(),
        )
        .window(
            nav_window(
                LAUNCH,
                role(
                    Layer::Overlay,
                    Anchor::all(),
                    -1,
                    ShellRole::View,
                    "launch-placeholder",
                ),
                LayoutStyle::default(),
            )
            .container(placeholder)
            .takes_keyboard(),
        )
        // After the placeholder's: recent apps stacks over it.
        .window(
            nav_window(
                RUNNING_APPS,
                role(
                    Layer::Overlay,
                    Anchor::all(),
                    -1,
                    ShellRole::View,
                    "running-apps",
                ),
                LayoutStyle::default(),
            )
            .container(running)
            .takes_keyboard(),
        )
        // Edge strips only take touches; the compositor never draws them.
        .window(
            nav_window(
                BOTTOM_EDGE,
                // Above the keyboard, in the gap it leaves under its keys;
                // zone -1 keeps it on the edge rather than above the
                // keyboard's zone.
                role(
                    Layer::Overlay,
                    Anchor::BOTTOM | sides,
                    -1,
                    ShellRole::Edge,
                    "bottom-edge",
                ),
                strip,
            )
            .transparent(),
        )
        .window(
            nav_window(
                PANEL,
                role(Layer::Overlay, Anchor::all(), -1, ShellRole::Panel, "panel"),
                LayoutStyle::default(),
            )
            .container(panel(CONTROL_CENTER, BelowBar(ControlCenterScreen))),
        )
        .window(
            nav_window(
                TOP_EDGE,
                role(
                    Layer::Overlay,
                    Anchor::TOP | sides,
                    -1,
                    ShellRole::Edge,
                    "top-edge",
                ),
                bar.clone(),
            )
            .transparent(),
        )
        .window(
            nav_window(
                STATUS_BAR,
                role(
                    Layer::Overlay,
                    Anchor::TOP | sides,
                    DEFAULT_BAR_HEIGHT as i32,
                    ShellRole::Bar,
                    "status-bar",
                ),
                bar,
            )
            .container(
                container(STATUS, StatusBarScreen)
                    .initially_open()
                    // Out of the way of a fullscreen app: with nothing
                    // shown, the window is hidden.
                    .close(OnExternal(ExternalEvent::FullscreenEntered), INSTANT)
                    .open(OnExternal(ExternalEvent::FullscreenLeft), INSTANT),
            )
            .no_input(),
        )
}

fn main() -> std::process::ExitCode {
    // An auth worker runs PAM and exits; it never gets past this.
    lockscreen::run_worker_if_asked();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let mut app = lockscreen::base_app();
    // The launcher carries several components' namespaces: it names
    // itself.
    app.add_module(ConfigModule::new().app("org.mechanix.launcher"))
        .add_module(PulseAudioModule)
        .add_module(VolumeControlModule)
        .add_module(
            WaylandModule::new()
                .bind::<WlCompositor>()
                .bind::<ZwpLinuxDmabufV1>()
                .bind::<XdgWmBase>()
                .bind::<WlSeat>()
                .bind::<ZwlrLayerShellV1>(),
        )
        .add_module(TextInputModule)
        .add_module(ToplevelsModule)
        .add_module(ActivationModule)
        .add_module(RegistryModule {
            data_dirs: apps::host_data_dirs(),
        })
        // The desktop's icon theme, for every screen's app icons and the
        // Settings portal.
        .add_module(IconThemeModule::from_env())
        // Places the previews before presentation commits a frame.
        .add_module(RunningAppsModule)
        .add_module(PresentationModule {
            app_id: "mechanix.launcher".into(),
            budget: lockscreen::BUDGET,
        });

    let cfg = NavConfig::default();
    let bottom_gap = KEYBOARD_BOTTOM_GAP;
    app.add_module(navigation(cfg, AppDrawer::new()))
        .add_module(StatusBarModule)
        .add_module(NotificationsModule)
        .add_module(OngoingNotificationsModule)
        .add_module(OsdModule)
        .add_module(PolkitAgentModule)
        .add_module(BluetoothAgentModule)
        .add_module(NetworkAgentModule)
        .add_module(KeyringPrompterModule)
        .add_module(ObexAgentModule)
        .add_module(PortalModule);
    app.add_module(KeyboardModule { bottom_gap });
    app.add_module(QuickSettingsModule)
        .add_module(PowerMenuModule::default())
        .add_module(MprisModule)
        .add_module(SessionModule)
        .add_module(MxpowerdModule)
        .add_module(InputDevicesModule)
        .add_module(ShortcutsModule)
        .add_module(GamepadModule);
    // Last, so its lock windows stack above everything else's.
    app.add_module(LockscreenModule {
        settings: LockSettings::default(),
    });

    app.system(on_container_shown)
        .system(on_wake)
        .system(on_lock);
    actions::install(&mut app);

    app.run()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::sync::LazyLock;

    use super::*;
    use app_drawer::{GEIST_MONO, GEIST_MONO_BOLD, GEIST_MONO_LIGHT};
    use mecha_wayland::mechanix_widgets::prelude::FontBook;
    use screen::OrientationModule;
    use status_bar::{DEFAULT_ICON_SIZE, StatusIcons};

    /// Twenty apps, each with its own SVG icon (about what the 4a has), so
    /// the budget doesn't depend on the host's installed apps.
    fn fixture_apps() -> PathBuf {
        /// Written once: tests build launchers side by side.
        static DATA: LazyLock<PathBuf> = LazyLock::new(write_fixture);
        DATA.clone()
    }

    fn write_fixture() -> PathBuf {
        let data = std::env::temp_dir().join(format!("launcher-budget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let apps = data.join("applications");
        let icons = mecha_wayland::icons::fixture_hicolor(&data);
        std::fs::create_dir_all(&apps).unwrap();
        for i in 0..20u32 {
            let id = format!("app{i:02}");
            std::fs::write(
                apps.join(format!("{id}.desktop")),
                format!(
                    "[Desktop Entry]\nType=Application\nName=App {}\nExec=true\nIcon={id}\n",
                    char::from(b'A' + i as u8)
                ),
            )
            .unwrap();
            // A distinct colour and shape per app, so no two icons share a slot.
            let (r, g, b) = ((i * 37) % 256, (i * 91) % 256, (i * 151) % 256);
            std::fs::write(
                icons.join(format!("{id}.svg")),
                format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><rect width="48" height="48" rx="{}" fill="#{r:02x}{g:02x}{b:02x}"/><circle cx="{}" cy="24" r="8" fill="#fff"/></svg>"##,
                    i % 12,
                    8 + i
                ),
            )
            .unwrap();
        }
        data
    }

    /// The launcher's UI as `main` builds it, without the compositor and
    /// D-Bus: the theme, the font, the status icons, every nav window and
    /// screen, and the keyboard.
    pub(crate) fn launcher() -> App {
        let mut app = App::new();
        app.add_module(LayoutModule)
            .add_module(RingModule::default())
            .add_module(TimerModule)
            .add_module(PaintModule)
            .add_module(WindowModule)
            .add_module(OrientationModule)
            .add_module(InteractivityModule)
            .add_module(AnimationModule)
            .add_module(ScrollModule)
            .add_module(NavigationModule)
            .add_module(RenderModule::default())
            .add_module(RunningAppsModule)
            .insert_resource(Atlas::new());
        app.add_module(MechanixTheme::dark());
        let (regular, light, bold) = {
            let mut atlas = app.resource_mut::<Atlas>();
            (
                atlas.add_font(GEIST_MONO).expect("GeistMono font loads"),
                atlas
                    .add_font(GEIST_MONO_LIGHT)
                    .expect("GeistMono Light font loads"),
                atlas
                    .add_font(GEIST_MONO_BOLD)
                    .expect("GeistMono Bold font loads"),
            )
        };
        app.insert_resource(FontBook::new(regular).light(light).bold(bold));
        let icons = StatusIcons::load(&mut app.resource_mut::<Atlas>(), DEFAULT_ICON_SIZE)
            .expect("Status bar icons load");
        app.insert_resource(icons);
        // The registry and icon theme, as `main` installs them, with the
        // fixture apps, which the drawer lists.
        let data = fixture_apps();
        let data_dirs = std::slice::from_ref(&data);
        let installed = apps::scan(data_dirs, &apps::EntryEnv::from_env());
        app.insert_resource(apps::Registry::fixture(installed, vec![]));
        app.insert_resource(mecha_wayland::icons::IconTheme::for_data_dirs(
            data_dirs, None, "hicolor",
        ));
        // PresentationModule registers Role; it needs a live compositor.
        app.register_component::<Role>();
        app.add_module(navigation(NavConfig::default(), AppDrawer::new()));
        keyboard::spawn_ui(&mut app, KEYBOARD_BOTTOM_GAP);
        app.tick();
        app
    }

    /// `(mono, colour)` pages: glyph and icon pages, then image pages.
    fn pages(app: &App) -> (u32, u32) {
        let atlas = app.resource::<Atlas>();
        let (mut mono, mut color) = (0, 0);
        for page in atlas.pages() {
            match atlas.class(page.id()) {
                Class::Glyph | Class::Icon => mono += 1,
                Class::Image => color += 1,
                Class::External => {}
            }
        }
        (mono, color)
    }

    /// Rebuild at `scale` and rescale every window's tree, as presentation
    /// does for a window's preferred scale.
    fn rescale(app: &mut App, scale: f32) {
        assert!(app.resource_mut::<Atlas>().set_scale(scale));
        let windows: Vec<NodeId> = app.resource::<Windows>().iter().collect();
        let mut targets = Vec::new();
        for w in windows {
            targets.push(w);
            targets.extend(app.descendants(w));
        }
        app.emit(Rescaled, targets);
        app.tick();
    }

    /// The whole launcher goes idle: rounds of tick and `BeforeWait`, as
    /// the runner's turns run them, leave no work pending, so the runner
    /// blocks rather than going round forever.
    #[test]
    fn the_launcher_goes_idle() {
        let mut app = launcher();
        let rounds = (0..10)
            .take_while(|_| {
                app.tick();
                app.signal(BeforeWait);
                app.flush();
                app.has_pending_work()
            })
            .count();
        assert!(rounds < 10, "work is still pending after ten rounds");
    }

    #[test]
    fn the_launcher_fits_its_budget_at_1x_and_2x() {
        let budget = lockscreen::BUDGET;
        let mut app = launcher();
        let at_1x = pages(&app);
        rescale(&mut app, 2.0);
        let at_2x = pages(&app);
        eprintln!("pages (mono, colour): 1x {at_1x:?}, 2x {at_2x:?}");
        for (scale, (mono, color)) in [(1, at_1x), (2, at_2x)] {
            assert!(
                mono <= budget.mono_pages && color <= budget.color_pages,
                "{scale}x: {mono} mono and {color} colour pages over {budget:?}"
            );
        }
    }
}
