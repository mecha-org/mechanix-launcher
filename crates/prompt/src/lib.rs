//! The shell's prompts: what each question the shell puts to the user
//! shares, whatever it asks.
//!
//! A prompt is a window on the overlay layer, with the `prompt` shell role
//! (mx_shell_surface_v1), above every other shell window. It keeps to the
//! space other surfaces leave (exclusive zone 0): below the status bar,
//! and above the keyboard while the keyboard reserves its space, so what
//! is typed into stays in view. Its view draws the question, usually as a
//! bottom sheet. Beneath it the compositor draws a full-screen scrim
//! (`mx_shell_surface_v1.set_scrim`) that dims and blocks everything else,
//! the bar included. [`spawn`] makes the window, hidden.
//!
//! One prompt shows at a time. Two at once would stack in creation order,
//! not request order, and the hidden one could take the keyboard focus
//! from the one on top. So a prompt asks for the turn ([`ask`]) and gives
//! it back when it closes ([`close`]); one asked for while another shows
//! waits, first come first served, its window hidden, and leaves the
//! keyboard focus alone. When its turn comes its window shows and
//! [`PromptTurn`] tells it to draw what it has to ask by then.
//!
//! Each owner has at most one prompt, shown or waiting. Closing a waiting
//! one (its request was cancelled) takes it out of the line.

use std::collections::{HashMap, VecDeque};

use mecha_wayland::prelude::*;

pub mod picker;
pub mod question;
pub mod sheet;

/// The backdrop: Surface Container Lowest, what is under it faint through
/// it.
const SCRIM_OPACITY: f32 = 0.85;

fn scrim_color(app: &App) -> Color {
    app.color(ColorRole::SurfaceContainerLowest)
        .with_alpha(SCRIM_OPACITY)
}

/// Who shows a prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Owner {
    Polkit,
    Bluetooth,
    Network,
    /// The desktop portal's "Open with" sheet.
    Portal,
    /// Running apps asking before an app is force closed.
    ForceClose,
    /// The system prompter: keyring and gpg passwords.
    Keyring,
}

/// It is `Owner`'s turn: its window shows; draw the prompt that waited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromptTurn(pub Owner);
impl Signal for PromptTurn {}

/// A prompt now shows (`true`), or none does any more. Not raised as one
/// prompt hands the turn to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromptShowing(pub bool);
impl Signal for PromptShowing {}

/// The prompt shown, those waiting, in order, and each owner's window.
#[derive(Debug, Default)]
pub struct PromptQueue {
    shown: Option<Owner>,
    waiting: VecDeque<Owner>,
    windows: HashMap<Owner, NodeId>,
    /// Whether each owner's window takes the keyboard while it shows
    /// (see [`spawn`]).
    keyboards: HashMap<Owner, bool>,
    /// Whether each owner's prompt gives up on a tap on its scrim
    /// (see [`spawn`]).
    dismissables: HashMap<Owner, bool>,
    /// What [`PromptShowing`] last said. Whether a prompt shows derives
    /// from `shown`; this only keeps the signal from repeating itself.
    signalled: bool,
}
impl Resource for PromptQueue {}

impl PromptQueue {
    /// The prompt shown, if any.
    pub fn shown(&self) -> Option<Owner> {
        self.shown
    }

    /// Whether `owner` waits for its turn.
    pub fn is_waiting(&self, owner: Owner) -> bool {
        self.waiting.contains(&owner)
    }

    /// `owner` wants to show: true if it may now (nothing shown, or its
    /// own prompt already is), else it waits in line.
    fn request(&mut self, owner: Owner) -> bool {
        match self.shown {
            None => {
                self.shown = Some(owner);
                true
            }
            Some(shown) if shown == owner => true,
            Some(_) => {
                if !self.is_waiting(owner) {
                    self.waiting.push_back(owner);
                }
                false
            }
        }
    }

    /// `owner`'s prompt closed, or stopped waiting. The next in line, if
    /// it now shows.
    fn release(&mut self, owner: Owner) -> Option<Owner> {
        self.waiting.retain(|w| *w != owner);
        if self.shown != Some(owner) {
            return None;
        }
        self.shown = self.waiting.pop_front();
        self.shown
    }
}

/// Install the queue; safe to call more than once.
pub fn install(app: &mut App) {
    if !app.has_resource::<PromptQueue>() {
        app.init_resource::<PromptQueue>();
        app.system(on_theme_changed);
    }
}

fn on_theme_changed(app: &mut App, _: &ThemeChanged) {
    let window = {
        let q = app.resource::<PromptQueue>();
        q.shown.and_then(|owner| q.windows.get(&owner).copied())
    };
    if let Some(window) = window {
        set_window_scrim(app, window, Some(scrim_color(app)));
    }
}

/// Spawn `owner`'s window, hidden, as `namespace`, with its compositor
/// scrim configured. With `keyboard`, the keyboard is the window's while it
/// shows (it has something to type into); hidden, it takes nothing. With
/// `dismissable`, a tap on the scrim gives the prompt up as a dismissal
/// (separate from cancelling; owners map it to cancel by default);
/// without it the scrim does nothing and the prompt stays until answered.
/// Spawn the view into the window returned. Install before the on-screen
/// keyboard.
pub fn spawn(
    app: &mut App,
    owner: Owner,
    namespace: &str,
    keyboard: bool,
    dismissable: bool,
) -> NodeId {
    install(app);
    let role = Role::Layer(LayerRole {
        layer: Layer::Overlay,
        anchor: Anchor::all(),
        // Within the zones others reserve: below the bar, above the
        // keyboard. The compositor scrim covers the rest.
        exclusive_zone: 0,
        namespace: namespace.into(),
        keyboard_interactivity: if keyboard {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::None
        },
        shell_role: Some(ShellRole::Prompt),
    });
    let root = app.root();
    let window = app
        .spawn_with(
            root,
            window()
                .title(namespace)
                .layout(LayoutStyle::default())
                .clear(Color::TRANSPARENT),
            (role,),
        )
        .id();
    let mut queue = app.resource_mut::<PromptQueue>();
    queue.windows.insert(owner, window);
    queue.keyboards.insert(owner, keyboard);
    queue.dismissables.insert(owner, dismissable);
    set_window_scrim(app, window, Some(scrim_color(app)));
    set_window_hidden(app, window, true);
    window
}

/// Ask for `owner`'s turn. True if it has it now: its window shows, and
/// the caller draws the prompt. False, it waits for [`PromptTurn`].
pub fn ask(app: &mut App, owner: Owner) -> bool {
    install(app);
    let now = app.resource_mut::<PromptQueue>().request(owner);
    if now {
        show(app, owner, true);
    } else {
        tracing::info!("prompt: {owner:?} waits for the prompt shown");
    }
    now
}

/// Whether `owner`'s prompt has the turn: its window shows.
pub fn has_turn(app: &App, owner: Owner) -> bool {
    app.resource::<PromptQueue>().shown == Some(owner)
}

/// Whether `owner`'s prompt gives up on a tap on its scrim (see [`spawn`]).
pub fn owner_dismissable(app: &App, owner: Owner) -> bool {
    app.has_resource::<PromptQueue>()
        && app
            .resource::<PromptQueue>()
            .dismissables
            .get(&owner)
            .copied()
            .unwrap_or(false)
}

/// Whether the prompt shown (if any) gives up on a tap on its scrim.
pub fn shown_dismissable(app: &App) -> bool {
    if !app.has_resource::<PromptQueue>() {
        return false;
    }
    let q = app.resource::<PromptQueue>();
    q.shown
        .and_then(|owner| q.dismissables.get(&owner).copied())
        .unwrap_or(false)
}

/// Whether the prompt shown (if any) takes the keyboard while it shows:
/// it has something to type into. The host halves the keyboard's space
/// for it, and keeps the keyboard itself for the others.
pub fn shown_needs_keyboard(app: &App) -> bool {
    if !app.has_resource::<PromptQueue>() {
        return false;
    }
    let q = app.resource::<PromptQueue>();
    q.shown
        .and_then(|owner| q.keyboards.get(&owner).copied())
        .unwrap_or(false)
}

/// `owner`'s prompt closed, or its request ended while waiting: its window
/// hides, and the next in line gets the turn.
pub fn close(app: &mut App, owner: Owner) {
    install(app);
    if has_turn(app, owner) {
        show(app, owner, false);
    }
    if let Some(next) = app.resource_mut::<PromptQueue>().release(owner) {
        show(app, next, true);
        app.signal(PromptTurn(next));
    }
    if app.resource::<PromptQueue>().shown.is_none() {
        sync_showing(app);
    }
}

/// Show or hide `owner`'s window.
fn show(app: &mut App, owner: Owner, shown: bool) {
    if shown {
        sync_showing(app);
    }
    let window = app.resource::<PromptQueue>().windows.get(&owner).copied();
    if let Some(window) = window {
        if shown {
            set_window_scrim(app, window, Some(scrim_color(app)));
        }
        set_window_hidden(app, window, !shown);
    }
}

/// Raise [`PromptShowing`] if what shows has changed since it last spoke.
fn sync_showing(app: &mut App) {
    let now = app.resource::<PromptQueue>().shown.is_some();
    let was = std::mem::replace(&mut app.resource_mut::<PromptQueue>().signalled, now);
    if was != now {
        app.signal(PromptShowing(now));
    }
}

/// Whether a prompt shows now.
pub fn is_showing(app: &App) -> bool {
    app.has_resource::<PromptQueue>() && app.resource::<PromptQueue>().shown.is_some()
}

/// An icon that draws nothing: in place of one that did not load.
const NO_ICON: Bitmap = Bitmap {
    width: 0,
    height: 0,
    format: Format::R8,
    pixels: Vec::new(),
};

/// `svg` as an icon `size` pixels high. One that does not load is left
/// blank, and logged as `what`: the prompt still asks without it.
pub fn icon(atlas: &mut Atlas, svg: &'static [u8], size: u32, what: &str) -> SpriteId {
    atlas.insert_svg(svg, size).unwrap_or_else(|e| {
        tracing::error!("prompt: the {what} icon did not load: {e:?}");
        atlas
            .insert(Class::Icon, &NO_ICON)
            .expect("an empty icon always inserts")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Owner::*;

    #[test]
    fn the_first_shows_and_the_next_waits() {
        let mut q = PromptQueue::default();
        assert!(q.request(Polkit));
        assert!(!q.request(Bluetooth));
        assert_eq!(q.shown(), Some(Polkit));
        assert!(q.is_waiting(Bluetooth));
    }

    #[test]
    fn closing_hands_the_turn_on() {
        let mut q = PromptQueue::default();
        q.request(Bluetooth);
        q.request(Polkit);
        assert_eq!(q.release(Bluetooth), Some(Polkit));
        assert_eq!(q.shown(), Some(Polkit));
        assert!(!q.is_waiting(Polkit));
        assert_eq!(q.release(Polkit), None);
        assert_eq!(q.shown(), None);
    }

    #[test]
    fn the_one_shown_asking_again_still_shows() {
        let mut q = PromptQueue::default();
        q.request(Polkit);
        assert!(q.request(Polkit));
        assert!(!q.is_waiting(Polkit));
    }

    #[test]
    fn a_waiting_one_waits_once() {
        let mut q = PromptQueue::default();
        q.request(Polkit);
        q.request(Bluetooth);
        q.request(Bluetooth);
        assert_eq!(q.release(Polkit), Some(Bluetooth));
        assert_eq!(q.release(Bluetooth), None);
    }

    /// Cancelled while waiting: out of line, and nothing else moves.
    #[test]
    fn a_waiting_one_released_leaves_the_line() {
        let mut q = PromptQueue::default();
        q.request(Polkit);
        q.request(Bluetooth);
        assert_eq!(q.release(Bluetooth), None);
        assert_eq!(q.shown(), Some(Polkit));
        assert_eq!(q.release(Polkit), None);
        assert_eq!(q.shown(), None);
    }

    #[test]
    fn releasing_what_is_not_there_does_nothing() {
        let mut q = PromptQueue::default();
        assert_eq!(q.release(Polkit), None);
        q.request(Bluetooth);
        assert_eq!(q.release(Polkit), None);
        assert_eq!(q.shown(), Some(Bluetooth));
    }

    /// A broken icon is left blank, not fatal.
    #[test]
    fn an_icon_that_does_not_load_is_blank() {
        let mut atlas = Atlas::new();
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect width="20" height="20"/></svg>"#;
        let good = icon(&mut atlas, svg, 20, "square");
        let broken = icon(&mut atlas, b"not an svg", 20, "broken");
        assert_ne!(good, broken);
    }

    /// Showing starts with the first prompt and ends with the last, not
    /// as the turn passes between them.
    #[test]
    fn showing_spans_the_prompts() {
        let mut app = App::new();
        #[derive(Default)]
        struct Seen(Vec<bool>);
        impl Resource for Seen {}
        app.init_resource::<Seen>();
        app.system(|app: &mut App, e: &PromptShowing| {
            app.resource_mut::<Seen>().0.push(e.0);
        });
        assert!(ask(&mut app, Bluetooth));
        assert!(!ask(&mut app, Polkit));
        close(&mut app, Bluetooth);
        assert!(is_showing(&app));
        close(&mut app, Polkit);
        app.flush();
        assert!(!is_showing(&app));
        assert_eq!(app.resource::<Seen>().0, vec![true, false]);
    }

    /// The shown prompt's keyboard need follows which owner shows.
    #[test]
    fn shown_needs_keyboard_follows_the_shown_owner() {
        let mut app = App::new();
        assert!(!shown_needs_keyboard(&app));
        assert!(ask(&mut app, Bluetooth));
        // Nothing spawned for it: needs none.
        assert!(!shown_needs_keyboard(&app));
        app.resource_mut::<PromptQueue>()
            .keyboards
            .insert(Bluetooth, true);
        assert!(shown_needs_keyboard(&app));
        close(&mut app, Bluetooth);
        assert!(!shown_needs_keyboard(&app));
    }

    /// Dismissability follows the shown owner, and defaults to no.
    #[test]
    fn shown_dismissable_follows_the_shown_owner() {
        let mut app = App::new();
        assert!(!shown_dismissable(&app));
        assert!(!owner_dismissable(&app, ForceClose));
        assert!(ask(&mut app, ForceClose));
        assert!(!shown_dismissable(&app));
        app.resource_mut::<PromptQueue>()
            .dismissables
            .insert(ForceClose, true);
        assert!(owner_dismissable(&app, ForceClose));
        assert!(shown_dismissable(&app));
        close(&mut app, ForceClose);
        assert!(!shown_dismissable(&app));
    }

    /// Cancelling a waiting (or absent) prompt while another is shown must
    /// keep `is_showing` true and emit no spurious `PromptShowing(false)`.
    #[test]
    fn closing_a_waiting_prompt_keeps_showing_true() {
        let mut app = App::new();
        #[derive(Default)]
        struct Seen(Vec<bool>);
        impl Resource for Seen {}
        app.init_resource::<Seen>();
        app.system(|app: &mut App, e: &PromptShowing| {
            app.resource_mut::<Seen>().0.push(e.0);
        });
        assert!(ask(&mut app, Polkit));
        assert!(!ask(&mut app, Bluetooth));
        close(&mut app, Bluetooth);
        close(&mut app, Network);
        app.flush();
        assert!(is_showing(&app));
        assert_eq!(app.resource::<Seen>().0, vec![true]);

        close(&mut app, Polkit);
        app.flush();
        assert!(!is_showing(&app));
        assert_eq!(app.resource::<Seen>().0, vec![true, false]);
    }

    #[test]
    fn the_turn_is_signalled() {
        let mut app = App::new();
        #[derive(Default)]
        struct Turns(Vec<Owner>);
        impl Resource for Turns {}
        app.init_resource::<Turns>();
        app.system(|app: &mut App, e: &PromptTurn| {
            app.resource_mut::<Turns>().0.push(e.0);
        });
        assert!(ask(&mut app, Bluetooth));
        assert!(!ask(&mut app, Polkit));
        assert!(has_turn(&app, Bluetooth));
        close(&mut app, Bluetooth);
        app.flush();
        assert!(has_turn(&app, Polkit));
        assert_eq!(app.resource::<Turns>().0, vec![Polkit]);
    }
}
