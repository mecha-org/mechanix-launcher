//! The shell's prompts: what each question the shell puts to the user
//! shares, whatever it asks.
//!
//! A prompt is a full-screen window on the overlay layer, with the
//! `prompt` shell role (mx_shell_surface_v1), above every other shell
//! window; its view draws the question, usually as a bottom sheet over a
//! backdrop. [`spawn`] makes the window, hidden.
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

pub mod question;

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

/// The prompt shown, those waiting, in order, and each owner's window.
#[derive(Debug, Default)]
pub struct PromptQueue {
    shown: Option<Owner>,
    waiting: VecDeque<Owner>,
    windows: HashMap<Owner, NodeId>,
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
    }
}

const ALL_SIDES: Anchor = Anchor::from_bits_truncate(
    Anchor::TOP.bits() | Anchor::BOTTOM.bits() | Anchor::LEFT.bits() | Anchor::RIGHT.bits(),
);

/// Spawn `owner`'s window, hidden, as `namespace`. With `keyboard`, the
/// keyboard is its while it shows (it has something to type into);
/// hidden, it takes nothing. Spawn the view into the window returned.
/// Install before the on-screen keyboard.
pub fn spawn(app: &mut App, owner: Owner, namespace: &str, keyboard: bool) -> NodeId {
    install(app);
    let role = Role::Layer(LayerRole {
        layer: Layer::Overlay,
        anchor: ALL_SIDES,
        // Over the zones others reserve: the backdrop dims the status bar.
        exclusive_zone: -1,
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
    app.resource_mut::<PromptQueue>()
        .windows
        .insert(owner, window);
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
}

fn show(app: &mut App, owner: Owner, shown: bool) {
    let window = app.resource::<PromptQueue>().windows.get(&owner).copied();
    if let Some(window) = window {
        set_window_hidden(app, window, !shown);
    }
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
