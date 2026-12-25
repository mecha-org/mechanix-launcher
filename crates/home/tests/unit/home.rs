//! Exercise paging and real input routing without a compositor. ContactInput
//! verifies capture and child clicks; ticks apply layout before the next gesture.
//! Included as a unit-test module so private gesture state stays private.

use super::*;
use crate::items::HomeItem;
use mecha_wayland::mechanix_widgets::prelude::FontBook;

#[derive(Default)]
struct ChildEvents {
    clicks: Vec<ContactId>,
    cancellations: Vec<ContactId>,
    claim_on_move: bool,
}
impl Resource for ChildEvents {}

/// Attach handlers to a page's logo as a stand-in for an interactive icon.
struct ObserveChild(NodeId);

impl Build for ObserveChild {
    type Widget = ObserveChild;
}

impl Widget for ObserveChild {
    type Builder = ObserveChild;

    fn build(b: Self, _: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        s.on::<Clicked>(b.0, |ctx, e| {
            ctx.resource_mut::<ChildEvents>().clicks.extend(e.contact);
        })
        .on::<PressCancelled>(b.0, |ctx, e| {
            ctx.resource_mut::<ChildEvents>()
                .cancellations
                .push(e.contact);
        })
        .on::<PressMoved>(b.0, |ctx, e| {
            if ctx.resource::<ChildEvents>().claim_on_move {
                ctx.claim_contact(e.contact);
            }
        });
        b
    }
}

struct Ui {
    app: App,
    window: NodeId,
    home: NodeId,
    start: Point,
}

impl Ui {
    fn new() -> Self {
        Self::with_apps(Vec::new())
    }

    /// Home on a device with `entries` installed.
    fn with_apps(entries: Vec<apps::DesktopApp>) -> Self {
        let mut app = App::new();
        app.add_module(LayoutModule)
            .add_module(PaintModule)
            .add_module(WindowModule)
            .add_module(InteractivityModule)
            .add_module(AnimationModule)
            .add_module(ScrollModule)
            .add_module(NavigationModule)
            .add_module(MechanixTheme::dark())
            .add_module(apps::RegistryModule {
                data_dirs: Vec::new(),
            })
            .init_resource::<ChildEvents>()
            .init_resource::<Timers>()
            .insert_resource(Atlas::new());
        let font = app
            .resource_mut::<Atlas>()
            .add_font(assets::fonts::GEIST_MONO)
            .unwrap();
        app.insert_resource(FontBook::new(font));
        app.insert_resource(apps::Registry::fixture(entries, Vec::new()));

        let root = app.root();
        let window = app
            .spawn(
                root,
                window().layout(LayoutStyle::default().size(px(480.0), px(800.0))),
            )
            .id();
        let home = HomeScreen.build(&mut app, window);
        let pages: Vec<NodeId> = app
            .widget::<Carousel>(home)
            .unwrap()
            .pages
            .iter()
            .map(|p| p.id())
            .collect();
        let logo_of = |app: &App, page: NodeId| {
            app.descendants(page)
                .find(|&node| app.widget::<Icon>(node).is_some())
                .expect("every page builds its logo")
        };
        // The first layout fits the grid; the second lays out its new
        // shape, which moves the logo centred in it.
        app.tick();
        app.tick();

        let rect = app
            .component::<ComputedLayout>(logo_of(&app, pages[0]))
            .unwrap()
            .rect;
        let start = Point::new(
            rect.x() + rect.width() / 2.0,
            rect.y() + rect.height() / 2.0,
        );
        // Observe what a tap at `start` hits: an item covering the logo,
        // else the logo.
        for &page in &pages {
            let child = app
                .descendants(page)
                .filter(|&node| app.widget::<HomeItem>(node).is_some())
                .filter(|&node| {
                    app.component::<ComputedLayout>(node)
                        .is_some_and(|l| l.rect.contains(start))
                })
                .last()
                .unwrap_or_else(|| logo_of(&app, page));
            app.spawn(root, ObserveChild(child));
        }
        app.tick();
        Self {
            app,
            window,
            home,
            start,
        }
    }

    /// Every page centres its logo at the same point. Apply layout after input
    /// so subsequent presses use the newly displayed page's geometry.
    fn input(&mut self, finger: u32, phase: ContactPhase, dx: f32, dy: f32) {
        self.app.signal(ContactInput {
            window: self.window,
            contact: ContactId::Touch(finger),
            phase,
            position: Point::new(self.start.x + dx, self.start.y + dy),
            time: 0,
        });
        self.app.tick();
    }

    fn press(&mut self, finger: u32) {
        self.input(finger, ContactPhase::Moved, 0.0, 0.0);
        self.input(finger, ContactPhase::Pressed, 0.0, 0.0);
    }

    fn drag(&self) -> Option<&Drag> {
        self.app
            .widget::<Carousel>(self.home)
            .unwrap()
            .drag
            .as_ref()
    }

    fn swipe(&mut self, dx: f32) {
        self.press(0);
        self.input(0, ContactPhase::Moved, dx, 0.0);
        self.input(0, ContactPhase::Released, dx, 0.0);
    }

    /// Check both navigation state and actual page visibility/layout, rather
    /// than relying on the page-change log as evidence of a successful switch.
    fn assert_page(&self, expected: usize) {
        let home = self.app.widget::<Carousel>(self.home).unwrap();
        assert_eq!(home.active_page, expected);
        for (index, page) in home.pages.iter().enumerate() {
            let display = if index == expected {
                Display::Flex
            } else {
                Display::Hidden
            };
            assert_eq!(
                self.app
                    .component::<LayoutStyle>(page.id())
                    .unwrap()
                    .display,
                display,
                "page {index}"
            );
        }
        let visible = self
            .app
            .component::<ComputedLayout>(home.pages[expected].id())
            .unwrap()
            .rect;
        let window = self
            .app
            .component::<ComputedLayout>(self.window)
            .unwrap()
            .rect;
        assert_eq!(visible.width(), window.width());
        assert_eq!(visible.height(), window.height());
    }
}

#[test]
fn builds_pages_with_only_the_first_visible() {
    let ui = Ui::new();
    let home = ui.app.widget::<Carousel>(ui.home).unwrap();
    assert!(home.pages.len() >= 2, "paging needs at least two pages");
    for page in &home.pages {
        let icons = ui
            .app
            .descendants(page.id())
            .filter(|&node| ui.app.widget::<Icon>(node).is_some())
            // Button glyphs (the debug toggle's) aren't the page's icon.
            .filter(|&node| {
                !ui.app.tree().ancestors(node).any(|a| {
                    ui.app
                        .widget::<mecha_wayland::mechanix_widgets::prelude::Button>(a)
                        .is_some()
                })
            })
            .count();
        assert_eq!(icons, 1);
    }
    ui.assert_page(0);
    assert!(ui.drag().is_none());
}

#[test]
fn taps_and_small_movements_leave_the_page_and_child_click_intact() {
    for dx in [0.0, AXIS_LOCK_THRESHOLD, -AXIS_LOCK_THRESHOLD] {
        let mut ui = Ui::new();
        ui.press(0);
        // The axis threshold is strict: reaching it is not enough to claim.
        ui.input(0, ContactPhase::Moved, dx, 0.0);
        assert!(!ui.drag().unwrap().claimed);
        ui.input(0, ContactPhase::Released, dx, 0.0);
        assert!(ui.drag().is_none());
        ui.assert_page(0);
        assert_eq!(
            ui.app.resource::<ChildEvents>().clicks,
            [ContactId::Touch(0)]
        );
        assert!(ui.app.resource::<ChildEvents>().cancellations.is_empty());
    }
}

#[test]
fn swipes_visit_each_adjacent_page_in_both_directions() {
    let mut ui = Ui::new();
    let pages = ui.app.widget::<Carousel>(ui.home).unwrap().pages.clone();
    let last = pages.len() - 1;
    for expected in 1..=last {
        // Just beyond axis lock is enough; there is no page-switch threshold.
        ui.swipe(-(AXIS_LOCK_THRESHOLD + 1.0));
        ui.assert_page(expected);
        assert!(ui.drag().is_none());
    }
    for expected in (0..last).rev() {
        // A longer swipe still advances only one page.
        ui.swipe(180.0);
        ui.assert_page(expected);
        assert!(ui.drag().is_none());
    }
    let home = ui.app.widget::<Carousel>(ui.home).unwrap();
    for (original, current) in pages.iter().zip(&home.pages) {
        assert_eq!(
            original.id(),
            current.id(),
            "switching preserves page nodes"
        );
    }
}

#[test]
fn outward_swipes_at_either_boundary_keep_the_current_page() {
    let mut ui = Ui::new();
    ui.swipe(30.0);
    ui.assert_page(0);
    assert!(ui.drag().is_none());

    let last = ui.app.widget::<Carousel>(ui.home).unwrap().pages.len() - 1;
    for _ in 0..last {
        ui.swipe(-30.0);
    }
    ui.assert_page(last);
    ui.swipe(-30.0);
    ui.assert_page(last);
    assert!(ui.drag().is_none());

    // A boundary swipe must not prevent a subsequent valid gesture.
    ui.swipe(30.0);
    ui.assert_page(last - 1);
}

#[test]
fn horizontal_drag_claims_once_cancels_child_and_switches_on_final_direction() {
    for sign in [-1.0, 1.0] {
        let mut ui = Ui::new();
        // The final direction is opposite `sign`, so start on a page that has
        // a neighbour in that direction.
        let (start, end) = if sign < 0.0 { (1, 0) } else { (0, 1) };
        if start != 0 {
            ui.swipe(-30.0);
        }
        ui.assert_page(start);
        *ui.app.resource_mut::<ChildEvents>() = ChildEvents::default();
        ui.press(0);
        ui.input(0, ContactPhase::Moved, sign * 20.0, 0.0);
        assert!(ui.drag().unwrap().claimed);
        // Claiming cancelled the child's press exactly once, right away.
        assert_eq!(
            ui.app.resource::<ChildEvents>().cancellations,
            [ContactId::Touch(0)]
        );
        ui.input(0, ContactPhase::Moved, sign * 40.0, 0.0);
        // Reverse before releasing: direction comes from final displacement.
        ui.input(0, ContactPhase::Moved, -sign * 30.0, 0.0);
        // Later moves keep the one claim and cancel nothing more.
        assert!(ui.drag().unwrap().claimed);
        ui.assert_page(start); // Claiming/moving alone must not change pages.
        ui.input(0, ContactPhase::Released, -sign * 30.0, 0.0);
        assert!(ui.drag().is_none());
        ui.assert_page(end);
        assert_eq!(
            ui.app.resource::<ChildEvents>().cancellations,
            [ContactId::Touch(0)]
        );
        assert!(ui.app.resource::<ChildEvents>().clicks.is_empty());
    }
}

#[test]
fn returning_to_the_press_position_does_not_switch_pages() {
    let mut ui = Ui::new();
    ui.press(0);
    ui.input(0, ContactPhase::Moved, -30.0, 0.0);
    assert!(ui.drag().unwrap().claimed);
    ui.input(0, ContactPhase::Moved, 0.0, 0.0);
    ui.input(0, ContactPhase::Released, 0.0, 0.0);
    ui.assert_page(0);
    assert!(ui.drag().is_none());
    assert!(ui.app.resource::<ChildEvents>().clicks.is_empty());
}

#[test]
fn claimed_drag_needs_no_extra_distance_at_release() {
    let mut ui = Ui::new();
    ui.press(0);
    ui.input(0, ContactPhase::Moved, -30.0, 0.0);
    assert!(ui.drag().unwrap().claimed);
    ui.input(0, ContactPhase::Moved, -1.0, 0.0);
    ui.input(0, ContactPhase::Released, -1.0, 0.0);
    ui.assert_page(1);
}

#[test]
fn vertical_lock_prevents_paging_and_resets_on_the_next_press() {
    for dy in [-20.0, 20.0] {
        let mut ui = Ui::new();
        ui.press(0);
        ui.input(0, ContactPhase::Moved, -2.0, dy);
        ui.input(0, ContactPhase::Moved, -40.0, dy);
        assert!(!ui.drag().unwrap().claimed);
        assert!(ui.app.resource::<ChildEvents>().cancellations.is_empty());
        ui.input(0, ContactPhase::Released, -40.0, dy);
        assert!(ui.drag().is_none());
        ui.assert_page(0);

        ui.press(1);
        ui.input(1, ContactPhase::Moved, -20.0, 0.0);
        assert!(
            ui.drag().unwrap().claimed,
            "a new press gets a fresh axis lock"
        );
        ui.input(1, ContactPhase::Released, -20.0, 0.0);
        ui.assert_page(1);
    }
}

#[test]
fn secondary_contacts_cannot_move_or_clear_the_active_drag() {
    let mut ui = Ui::new();
    ui.press(0);
    ui.press(1);
    ui.input(1, ContactPhase::Moved, -40.0, 0.0);
    assert_eq!(ui.drag().unwrap().contact, ContactId::Touch(0));
    assert!(!ui.drag().unwrap().claimed);
    ui.input(1, ContactPhase::Released, -40.0, 0.0);
    assert_eq!(ui.drag().unwrap().contact, ContactId::Touch(0));
    ui.assert_page(0);

    ui.press(2);
    ui.input(2, ContactPhase::Cancelled, 0.0, 0.0);
    assert_eq!(ui.drag().unwrap().contact, ContactId::Touch(0));
    ui.input(0, ContactPhase::Released, 0.0, 0.0);
    assert!(ui.drag().is_none());
    ui.assert_page(0);
}

#[test]
fn cancelled_gestures_do_not_switch_and_allow_the_next_press() {
    for dx in [0.0, -30.0] {
        let mut ui = Ui::new();
        ui.press(0);
        ui.input(0, ContactPhase::Moved, dx, 0.0);
        assert_eq!(ui.drag().unwrap().claimed, dx != 0.0);
        ui.input(0, ContactPhase::Cancelled, dx, 0.0);
        assert!(ui.drag().is_none());
        assert!(ui.app.resource::<ChildEvents>().clicks.is_empty());
        ui.assert_page(0);

        ui.swipe(-30.0);
        ui.assert_page(1);
    }
}

#[test]
fn child_claim_cancels_homes_pending_gesture() {
    let mut ui = Ui::new();
    ui.app.resource_mut::<ChildEvents>().claim_on_move = true;
    ui.press(0);
    // The child claims before Home's handler runs. Even a horizontal move
    // must not let Home reclaim the contact from that child.
    ui.input(0, ContactPhase::Moved, -20.0, 0.0);
    assert!(ui.drag().is_none());
    ui.input(0, ContactPhase::Released, -20.0, 0.0);
    ui.assert_page(0);
    assert_eq!(
        ui.app.resource::<ChildEvents>().clicks,
        [ContactId::Touch(0)]
    );
    assert!(ui.app.resource::<ChildEvents>().cancellations.is_empty());
}

use NavDirection::{Down, Left, Right, Up};

/// What the media player asked for.
#[derive(Default)]
struct Asked {
    opened: usize,
    toggled: usize,
}
impl Resource for Asked {}

/// Home with the keyboard: the app tile over the right end of the media
/// player, which has a player to show.
fn ui_with_items() -> Ui {
    use mecha_wayland::dbus::BusName;
    use services::mpris::{MediaCommand, MediaPlayer, PlaybackPosition, PlaybackStatus, Track};

    let mut ui = Ui::with_apps(vec![apps::DesktopApp {
        id: "Alacritty.desktop".into(),
        name: "Alacritty".into(),
        exec: vec!["alacritty".into()],
        icon: None,
        startup_wm_class: None,
        path: std::path::PathBuf::new(),
        dbus_activatable: false,
    }]);
    ui.app
        .init_resource::<Asked>()
        .system(|app: &mut App, _: &widgets::media_player::OpenPlayerApp| {
            app.resource_mut::<Asked>().opened += 1;
        })
        .system(|app: &mut App, c: &MediaCommand| {
            if matches!(c, MediaCommand::PlayPause(_)) {
                app.resource_mut::<Asked>().toggled += 1;
            }
        });
    let player = MediaPlayer {
        id: BusName::new("org.mpris.MediaPlayer2.test").unwrap().into(),
        status: PlaybackStatus::Paused,
        position: PlaybackPosition {
            at: std::time::Duration::ZERO,
            since: std::time::Instant::now(),
            rate: 1.0,
        },
        track: Track::default(),
        can_seek: false,
        desktop_entry: None,
        identity: None,
        pid: None,
        played_at: None,
    };
    let card = ui
        .app
        .widgets::<widgets::media_player::MediaCard>()
        .next()
        .unwrap()
        .0;
    ui.app
        .emit(widgets::media_player::ShowMedia(Some(player)), card);
    ui.app.resource_mut::<KeyboardWindow>().0 = Some(ui.window);
    ui.app.tick();
    ui.app.tick();
    ui
}

impl Ui {
    fn send(&mut self, intent: NavIntent) -> Option<NodeId> {
        self.app.signal(intent);
        self.app.tick();
        self.app.tick();
        self.app.resource::<NavFocus>().focused(self.window)
    }

    fn go(&mut self, direction: NavDirection) -> Option<NodeId> {
        self.send(NavIntent::Move(direction))
    }
}

#[test]
fn the_arrows_go_between_the_items_and_the_pages() {
    let mut ui = ui_with_items();
    let first = ui.go(Up).expect("home has items");
    // To the app tile, wherever it started.
    let tile = ui.go(Up).unwrap();
    let button = ui.go(Down).unwrap();
    assert_ne!(button, tile, "the play button is under the tile");
    let art = ui.go(Left).unwrap();
    assert!(![tile, button].contains(&art));
    assert!([tile, button, art].contains(&first));

    ui.send(NavIntent::Activate);
    assert_eq!(ui.app.resource::<Asked>().opened, 1, "the art");
    assert_eq!(ui.go(Left), Some(art), "no page that way");
    ui.assert_page(0);
    assert_eq!(ui.go(Right), Some(button));
    ui.send(NavIntent::Activate);
    assert_eq!(ui.app.resource::<Asked>().toggled, 1);
    assert_eq!(ui.app.resource::<Asked>().opened, 1);

    // The next page has no items, and can be left all the same.
    assert_eq!(ui.go(Right), None);
    ui.assert_page(1);
    ui.go(Right);
    ui.go(Down);
    ui.assert_page(1);
    assert_eq!(ui.go(Left), Some(button), "back where it was");
    ui.assert_page(0);

    // The tile ends its row too.
    assert_eq!(ui.go(Up), Some(tile));
    ui.go(Right);
    ui.assert_page(1);
}

#[test]
fn a_move_in_what_lies_over_home_does_not_turn_the_page() {
    let mut ui = ui_with_items();
    let size = LayoutStyle::default().absolute().size(px(50.0), px(50.0));
    let over = ui
        .app
        .spawn_with(ui.window, div(), (NavGroup::column().modal(),));
    let item = ui
        .app
        .spawn_with(over, div().style(size), (NavItem(true),))
        .id();
    ui.app.tick();
    for direction in [Right, Right, Right] {
        assert_eq!(ui.go(direction), Some(item));
    }
    ui.assert_page(0);
}
