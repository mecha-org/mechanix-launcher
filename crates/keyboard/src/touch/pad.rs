//! The keys by gamepad: a highlight that moves over them and the bars, and
//! buttons that press them.
//!
//! A button is one more finger: it presses a key through the same
//! [`flow`] and tracker as a touch, so holding, accents, caps lock, repeat
//! and feedback are the same. Only what it is on differs: a key it names,
//! not one resolved from a position.
//!
//! The highlight is kept as a place, not a key, and is on whatever is
//! nearest. So it stays put when the page, the bars or the emoji key
//! change under it.

use std::sync::LazyLock;
use std::time::Instant;

use mecha_wayland::prelude::*;
use xkbcommon::xkb::Keysym;

use super::defer::laid_out;
use super::flow;
use super::glue::{
    BarTarget, Kb, abort, bar_contact, bar_press, bar_release, bar_row_open, bar_row_step,
    key_geoms, rect_of,
};
use super::pointing_stick::Direction;
use crate::emoji_search;
use crate::feedbackd;
use crate::input::tap_direction;
use crate::layout::KeyAction;
use crate::pad::{FollowLayout, HideHighlight, KeysIntent, OnKeys, PadInUse, PadKey};
use crate::protocol::virtual_keyboard::keysym_text;
use crate::touch::flow::Board;
use crate::visibility::KeyboardVisibility;
use crate::widget::emoji_search_bar::{EmojiSearchBar, SearchPart};
use crate::widget::keyboard::{Keyboard, TopBar};
use crate::widget::suggestion_bar::SuggestionBar;

/// How far outside its key the ring lies, in the gap between keys, so it
/// shows on a latched key of its own colour too; and its width.
const RING_OUTSET: f32 = 3.0;
const RING_WIDTH: f32 = 3.0;

/// The highlight.
pub(crate) struct PadState {
    ring: Handle<Div>,
    /// Where it is, from the keyboard's bottom left corner, which the bars
    /// coming and going don't move. `None` in the middle of the keys.
    at: Option<Point>,
    /// The x that Up and Down keep to, so a wide key on the way doesn't
    /// shift the column.
    column: f32,
    shown: bool,
    /// The keys showed when last looked.
    keys_up: bool,
}

/// What the highlight can be on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    Key(usize),
    Bar(BarTarget),
}

/// Listen on the keyboard `me`, and make the ring: before the pop-ups,
/// which paint over it.
pub(crate) fn attach(s: &mut Spawner<'_, Keyboard>, me: Handle<Keyboard>) -> PadState {
    let ring = s.spawn(me, div().style(LayoutStyle::default().absolute().hidden()));
    s.on::<OnKeys>(me, |ctx, e| intent(ctx, e.0));
    s.on::<HideHighlight>(me, |ctx, _| {
        if std::mem::take(&mut ctx.me().pad.shown) {
            place_ring(ctx);
        }
    });
    s.on::<FollowLayout>(me, |ctx, _| {
        if ctx.me().pad.shown {
            place_ring(ctx);
        }
    });
    s.on_theme(ring, |ctx| {
        let color = ctx.color(ColorRole::Primary);
        let radius = match ctx.component::<Paint>() {
            Some(Paint::Quad(q)) => q.radii.top_left,
            _ => 0.0,
        };
        ctx.set_paint(ring_paint(color, radius));
    });
    PadState {
        ring,
        at: None,
        column: 0.0,
        shown: false,
        keys_up: false,
    }
}

fn ring_paint(color: Color, radius: f32) -> Paint {
    // Blended: the key shows through the middle.
    let quad = Quad::default()
        .radius(radius)
        .border(RING_WIDTH, color)
        .opaque(false);
    Paint::Quad(quad)
}

/// The keyboard may have come up or gone: each time it comes, the highlight
/// starts in the middle, showing if a gamepad brought it.
pub(crate) fn visibility_changed(ctx: &mut Context<'_, Keyboard>) {
    let up = {
        let v = ctx.resource::<KeyboardVisibility>();
        v.visible && !v.compact
    };
    if std::mem::replace(&mut ctx.me().pad.keys_up, up) == up {
        return;
    }
    let in_use = ctx.resource::<PadInUse>().0;
    let pad = &mut ctx.me().pad;
    pad.at = None;
    pad.shown = up && in_use;
    place_ring(ctx);
}

/// Milliseconds on a clock of the pad's own.
fn now() -> u32 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u32
}

/// The finger a button is: out of the way of `wl_touch`'s ids, which count
/// from 0.
fn contact(key: PadKey) -> ContactId {
    ContactId::Touch(u32::MAX - key as u32)
}

fn intent(ctx: &mut Context<'_, Keyboard>, intent: KeysIntent) {
    let time = now();
    // What can't be seen isn't moved or pressed; a named key can be.
    let was_shown = std::mem::replace(&mut ctx.me().pad.shown, true);
    match intent {
        KeysIntent::Key {
            key,
            pressed: false,
        } => {
            ctx.me().pad.shown = was_shown;
            release(ctx, key, time);
            return;
        }
        KeysIntent::Move(direction) => {
            if was_shown {
                move_by(ctx, direction, time);
            }
        }
        KeysIntent::Key {
            key: PadKey::Highlighted,
            ..
        } => {
            if was_shown {
                press_highlighted(ctx, time);
            }
        }
        KeysIntent::Key { key, .. } => press_named(ctx, key, time),
        KeysIntent::CaretLeft => caret(ctx, Direction::Left, time),
        KeysIntent::CaretRight => caret(ctx, Direction::Right, time),
        KeysIntent::Back => back(ctx),
    }
    place_ring(ctx);
}

fn direction(d: NavDirection) -> Direction {
    match d {
        NavDirection::Up => Direction::Up,
        NavDirection::Down => Direction::Down,
        NavDirection::Left => Direction::Left,
        NavDirection::Right => Direction::Right,
    }
}

fn move_by(ctx: &mut Context<'_, Keyboard>, d: NavDirection, time: u32) {
    let sideways = match d {
        NavDirection::Left => Some(false),
        NavDirection::Right => Some(true),
        NavDirection::Up | NavDirection::Down => None,
    };
    // In what a held key opened, while it is.
    if bar_row_open(ctx) {
        if let Some(right) = sideways {
            bar_row_step(ctx, right);
        }
        return;
    }
    if ctx.me().tracker.choices().is_some() {
        if let Some(right) = sideways {
            let out = ctx.me().tracker.step_choice(right);
            Kb(ctx).act(out, time);
        }
        return;
    }
    // The pointing stick, held: arrows.
    if ctx.me().tracker.pointing_stick().is_some() {
        feedbackd::key_pressed(ctx);
        tap_direction(ctx, direction(d), 1);
        return;
    }
    // Moving on types the key still held, as the next finger down does.
    release(ctx, PadKey::Highlighted, time);

    let items = items(ctx);
    let Some((bottom_left, from)) = highlighted(ctx, &items) else {
        return;
    };
    let rects: Vec<Rect> = items.iter().map(|(_, r)| *r).collect();
    let column = match ctx.me().pad.at {
        Some(_) => ctx.me().pad.column + bottom_left.x,
        None => middle(rects[from]).x,
    };
    let Some(to) = step(&rects, from, column, d) else {
        return;
    };
    let to = middle(rects[to]);
    let pad = &mut ctx.me().pad;
    pad.at = Some(Point::new(to.x - bottom_left.x, to.y - bottom_left.y));
    pad.column = if sideways.is_some() { to.x } else { column } - bottom_left.x;
}

fn press_highlighted(ctx: &mut Context<'_, Keyboard>, time: u32) {
    flow::finish(&mut Kb(ctx), time);
    let items = items(ctx);
    let Some((_, i)) = highlighted(ctx, &items) else {
        return;
    };
    match items[i].0 {
        Target::Key(index) => press_key(ctx, PadKey::Highlighted, index, time),
        Target::Bar(target) => bar_press(ctx, contact(PadKey::Highlighted), target),
    }
}

/// Press the current view's `key`, if it has one.
fn press_named(ctx: &mut Context<'_, Keyboard>, key: PadKey, time: u32) {
    // First, as it may be on another page after.
    flow::finish(&mut Kb(ctx), time);
    let me = ctx.me();
    let index = me.keys[me.current_view]
        .iter()
        .position(|k| !k.hidden && is_key(&k.action, key));
    if let Some(index) = index {
        press_key(ctx, key, index, time);
    }
}

fn is_key(action: &KeyAction, key: PadKey) -> bool {
    match (key, action) {
        (PadKey::Shift, KeyAction::Shift) => true,
        (PadKey::Backspace, KeyAction::EmitKeysym(ks)) => *ks == Keysym::BackSpace,
        (PadKey::Enter, KeyAction::EmitKeysym(ks)) => {
            matches!(*ks, Keysym::Return | Keysym::KP_Enter)
        }
        (PadKey::Space, KeyAction::EmitText(t)) => t == " ",
        (PadKey::Space, KeyAction::EmitKeysym(ks)) => keysym_text(*ks).as_deref() == Some(" "),
        _ => false,
    }
}

fn press_key(ctx: &mut Context<'_, Keyboard>, key: PadKey, index: usize, time: u32) {
    let Some(rect) = key_geoms(ctx).get(index).map(|g| g.rect) else {
        return;
    };
    let contact = contact(key);
    ctx.me().touch.last_time.insert(contact, time);
    flow::press_key(&mut Kb(ctx), contact, index, middle(rect), time);
}

/// Let go of `key`: nothing if its press ended some other way.
fn release(ctx: &mut Context<'_, Keyboard>, key: PadKey, time: u32) {
    let contact = contact(key);
    if bar_contact(ctx, contact).is_some() {
        bar_release(ctx);
        return;
    }
    if ctx.me().touch.last_time.remove(&contact).is_some() {
        flow::release(&mut Kb(ctx), contact, time);
    }
}

fn caret(ctx: &mut Context<'_, Keyboard>, d: Direction, time: u32) {
    flow::finish(&mut Kb(ctx), time);
    feedbackd::key_pressed(ctx);
    tap_direction(ctx, d, 1);
}

fn back(ctx: &mut Context<'_, Keyboard>) {
    let opened = bar_row_open(ctx) || ctx.me().tracker.overlay_open();
    abort(ctx);
    if opened {
        return;
    }
    if emoji_search::active(ctx) {
        emoji_search::exit(ctx);
        return;
    }
    Kb(ctx).close();
    // A field of the host's is left too, so the next moves are the screen's
    // and pressing it brings the keys back.
    if ctx.resource::<KeyboardWindow>().0.is_some() {
        ctx.signal(NavIntent::Back);
    }
}

/// Everything the highlight can be on, and where it is laid out. Nothing
/// until the view has been.
fn items(ctx: &mut Context<'_, Keyboard>) -> Vec<(Target, Rect)> {
    let geoms = key_geoms(ctx);
    if ctx.me().compact || !laid_out(&geoms) {
        return Vec::new();
    }
    let keys = geoms.iter().enumerate();
    let mut items: Vec<_> = keys.map(|(i, g)| (Target::Key(i), g.rect)).collect();
    let (top, bar, results, search) = {
        let me = ctx.me();
        (me.top, me.bar, me.results_bar, me.search_bar)
    };
    match top {
        TopBar::None => {}
        TopBar::Suggestions => cells(ctx, bar, BarTarget::Suggestion, &mut items),
        TopBar::Picker => parts(ctx, search, &mut items),
        TopBar::Searching => {
            cells(ctx, results, BarTarget::Result, &mut items);
            parts(ctx, search, &mut items);
        }
    }
    items.retain(|(_, r)| r.width() > 0.0 && r.height() > 0.0);
    items
}

fn cells(
    ctx: &mut Context<'_, Keyboard>,
    bar: Handle<SuggestionBar>,
    target: fn(Option<usize>) -> BarTarget,
    items: &mut Vec<(Target, Rect)>,
) {
    let Some(w) = ctx.widget::<SuggestionBar>(bar) else {
        return;
    };
    let filled: Vec<_> = w.cells().iter().copied().zip(w.filled().to_vec()).collect();
    for (i, (cell, _)) in filled.into_iter().enumerate().filter(|(_, (_, f))| *f) {
        if let Some(rect) = rect_of(ctx, cell) {
            items.push((Target::Bar(target(Some(i))), rect));
        }
    }
}

fn parts(
    ctx: &mut Context<'_, Keyboard>,
    bar: Handle<EmojiSearchBar>,
    items: &mut Vec<(Target, Rect)>,
) {
    let Some(w) = ctx.widget::<EmojiSearchBar>(bar) else {
        return;
    };
    let parts = [
        (SearchPart::Back, w.back()),
        (SearchPart::Field, Some(w.field())),
        (SearchPart::Clear, w.clear()),
    ];
    for (part, node) in parts {
        if let Some(rect) = node.and_then(|n| rect_of(ctx, n)) {
            items.push((Target::Bar(BarTarget::Search(Some(part))), rect));
        }
    }
}

/// The keyboard's bottom left corner, and the item the highlight is on.
fn highlighted(
    ctx: &mut Context<'_, Keyboard>,
    items: &[(Target, Rect)],
) -> Option<(Point, usize)> {
    let r = ctx.component::<ComputedLayout>()?.rect;
    let bottom_left = Point::new(r.origin.x, r.bottom());
    let at = match ctx.me().pad.at {
        Some(at) => Point::new(at.x + bottom_left.x, at.y + bottom_left.y),
        // Of the keys, without the bars over them.
        None => {
            let height = r.height() - ctx.me().bars_height();
            Point::new(r.origin.x + r.width() / 2.0, r.bottom() - height / 2.0)
        }
    };
    let rects = items.iter().map(|(_, r)| *r);
    Some((bottom_left, nearest(rects, at)?))
}

/// Put the ring where the highlight is, or away.
fn place_ring(ctx: &mut Context<'_, Keyboard>) {
    let rect = if ctx.me().pad.shown {
        let items = items(ctx);
        highlighted(ctx, &items).map(|(_, i)| items[i].1)
    } else {
        None
    };
    let origin = ctx
        .component::<ComputedLayout>()
        .map(|l| l.rect.origin)
        .unwrap_or_default();
    let style = match rect {
        Some(r) => LayoutStyle::default()
            .absolute()
            .size(
                px(r.width() + 2.0 * RING_OUTSET),
                px(r.height() + 2.0 * RING_OUTSET),
            )
            .inset(Insets::new(
                px(r.origin.y - origin.y - RING_OUTSET),
                auto(),
                auto(),
                px(r.origin.x - origin.x - RING_OUTSET),
            )),
        None => LayoutStyle::default().absolute().hidden(),
    };
    let color = ctx.color(ColorRole::Primary);
    let (ring, radius) = {
        let me = ctx.me();
        // Around a square key, square.
        let around = if me.radius > 0.0 { RING_OUTSET } else { 0.0 };
        (me.pad.ring, me.radius + around)
    };
    let Some(mut ring) = ctx.at(ring) else {
        return;
    };
    // It is asked for on every layout: only a change may make another.
    if ring.component::<LayoutStyle>() != Some(&style) {
        ring.set_style(style);
        ring.set_paint(ring_paint(color, radius));
    }
}

fn middle(r: Rect) -> Point {
    Point::new(r.origin.x + r.width() / 2.0, r.origin.y + r.height() / 2.0)
}

/// How far `x` is from the span `from..to`; 0 in it.
fn off(x: f32, from: f32, to: f32) -> f32 {
    (from - x).max(x - to).max(0.0)
}

/// The rect at `p`, else the nearest; of two as near, the one whose middle
/// is.
fn nearest(rects: impl Iterator<Item = Rect>, p: Point) -> Option<usize> {
    let far = |r: &Rect| {
        let edge = off(p.x, r.origin.x, r.right()).hypot(off(p.y, r.origin.y, r.bottom()));
        let m = middle(*r);
        (edge, (m.x - p.x).hypot(m.y - p.y))
    };
    rects
        .map(|r| far(&r))
        .enumerate()
        .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(i, _)| i)
}

/// The rect `d` of `rects[from]`. Left and Right go along its row, round
/// from end to end; Up and Down to the next row, at `column`.
fn step(rects: &[Rect], from: usize, column: f32, d: NavDirection) -> Option<usize> {
    let here = rects[from];
    let at = middle(here);
    let level =
        |a: Rect, b: Rect| (middle(a).y - middle(b).y).abs() < a.height().min(b.height()) / 2.0;
    let all = || rects.iter().copied().enumerate();
    let sign = match d {
        NavDirection::Left | NavDirection::Up => -1.0,
        NavDirection::Right | NavDirection::Down => 1.0,
    };
    match d {
        NavDirection::Left | NavDirection::Right => {
            // How far along the way it goes, round the end if behind.
            let x = |r: Rect| (middle(r).x - at.x) * sign;
            let row = all().filter(|(i, r)| *i != from && level(here, *r));
            row.min_by(|(_, a), (_, b)| {
                let (a, b) = (x(*a), x(*b));
                (a < 0.0).cmp(&(b < 0.0)).then(a.total_cmp(&b))
            })
            .map(|(i, _)| i)
        }
        NavDirection::Up | NavDirection::Down => {
            let y = |r: Rect| (middle(r).y - at.y) * sign;
            let past = || all().filter(|(_, r)| !level(here, *r) && y(*r) > 0.0);
            let (_, next) = past().min_by(|(_, a), (_, b)| y(*a).total_cmp(&y(*b)))?;
            let far = |r: Rect| {
                (
                    off(column, r.origin.x, r.right()),
                    (middle(r).x - column).abs(),
                )
            };
            past()
                .filter(|(_, r)| level(next, *r))
                .min_by(|(_, a), (_, b)| {
                    let (a, b) = (far(*a), far(*b));
                    a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
                })
                .map(|(i, _)| i)
        }
    }
}

#[cfg(test)]
mod tests {
    use NavDirection::{Down, Left, Right, Up};
    use wayland::fake::Fake;

    use super::*;
    use crate::complete::SuggestionsChanged;
    use crate::modifiers::shift::{Shift, ShiftState};
    use crate::pad::keys_take_pad;
    use crate::protocol::input_method::InputMethodState;
    use crate::protocol::virtual_keyboard::{Keystroke, VirtualKeyboardState};
    use crate::visibility::{KeyboardVisibilityExt, are_keys_visible};
    use crate::widget::suggestion_bar::{BarFeedback, BarLabel};

    /// Three rows: two keys, three, and a wide one between two.
    fn rows() -> Vec<Rect> {
        let r = |x: f32, y: f32, w: f32| Rect::new(x, y, w, 40.0);
        vec![
            r(0.0, 0.0, 145.0),
            r(150.0, 0.0, 145.0),
            r(0.0, 50.0, 95.0),
            // A short key, still in its row.
            Rect::new(100.0, 60.0, 95.0, 20.0),
            r(200.0, 50.0, 95.0),
            r(0.0, 100.0, 45.0),
            r(50.0, 100.0, 195.0),
            r(250.0, 100.0, 45.0),
        ]
    }

    #[test]
    fn sideways_goes_round_its_row() {
        let rows = rows();
        let go = |from, d| step(&rows, from, 0.0, d);
        assert_eq!(go(2, Right), Some(3));
        assert_eq!(go(3, Right), Some(4));
        assert_eq!(go(4, Right), Some(2));
        assert_eq!(go(2, Left), Some(4));
        assert_eq!(step(&rows[..1], 0, 0.0, Right), None, "alone");
    }

    #[test]
    fn up_and_down_keep_to_the_column() {
        let rows = rows();
        assert_eq!(step(&rows, 6, 220.0, Up), Some(4), "not over its middle");
        assert_eq!(step(&rows, 6, 60.0, Up), Some(2));
        assert_eq!(step(&rows, 3, 147.0, Up), Some(0), "between two");
        assert_eq!(step(&rows, 0, 72.0, Down), Some(2));
        assert_eq!(step(&rows, 0, 72.0, Up), None);
        assert_eq!(step(&rows, 5, 20.0, Down), None);
    }

    const VK: u32 = 50;
    const IM: u32 = 51;
    const BACKSPACE: u32 = 14;
    const ENTER: u32 = 28;
    const LEFT: u32 = 105;

    /// The keyboard in a 540 wide window, a field active, over a fake
    /// compositor.
    struct Rig {
        f: Fake,
        kb: NodeId,
    }

    impl Rig {
        fn new() -> Self {
            let mut f = Fake::new(&[], |m| m);
            let app = &mut f.app;
            app.add_module(LayoutModule)
                .add_module(PaintModule)
                .add_module(WindowModule)
                .add_module(InteractivityModule)
                .add_module(TimerModule)
                .insert_resource(Atlas::new());
            app.add_module(MechanixTheme::dark());
            app.register_component::<Role>();
            let mut im = InputMethodState::default();
            im.input_method = Some(ZwpInputMethodV2(ObjectId(IM)));
            im.current.active = true;
            app.insert_resource(im);
            let mut vk = VirtualKeyboardState {
                virtual_keyboard: Some(ZwpVirtualKeyboardV1(ObjectId(VK))),
                ..Default::default()
            };
            for (ks, code) in [
                (Keysym::BackSpace, BACKSPACE),
                (Keysym::Return, ENTER),
                (Keysym::Left, LEFT),
            ] {
                vk.keycodes.insert(ks, Keystroke { code, mods: 0 });
            }
            app.insert_resource(vk);
            crate::spawn_ui(app, 20.0);
            app.tick();
            let kb = keyboard(app);
            let window = app.component::<InWindow>(kb).unwrap().0.unwrap();
            let style = app.component::<LayoutStyle>(window).unwrap().clone();
            *app.component_mut::<LayoutStyle>(window).unwrap() = style.width(px(540.0));
            let mut rig = Rig { f, kb };
            rig.settle();
            rig
        }

        /// By pad, as Guide and a button do.
        fn shown() -> Self {
            let mut rig = Rig::new();
            crate::note_pad_use(&mut rig.f.app);
            rig.f.app.set_keyboard_visibility(true);
            rig.settle();
            rig.sent();
            rig
        }

        fn settle(&mut self) {
            for _ in 0..3 {
                self.f.app.tick();
            }
        }

        fn say(&mut self, i: KeysIntent) {
            self.f.app.signal(i);
            self.settle();
        }

        fn go(&mut self, d: NavDirection) {
            self.say(KeysIntent::Move(d));
        }

        fn key(&mut self, key: PadKey, pressed: bool) {
            self.say(KeysIntent::Key { key, pressed });
        }

        fn tap(&mut self, key: PadKey) {
            self.key(key, true);
            self.key(key, false);
        }

        /// Held long enough for a key's choices.
        fn long_press(&mut self) {
            let id = self.me().long_press_timer;
            self.f.app.emit(Timeout { id }, self.kb);
            self.settle();
        }

        /// The texts committed, and the keys pressed and let go of.
        fn sent(&mut self) -> (String, Vec<(u32, bool)>) {
            self.f.turn();
            let mut out = (String::new(), Vec::new());
            for r in self.f.requests() {
                let mut read = r.reader();
                if r.sender == ObjectId(IM) && r.opcode == 0 {
                    out.0 += &read.string().unwrap();
                } else if r.sender == ObjectId(VK) && r.opcode == 1 {
                    let (_, code, state) = (read.uint(), read.uint().unwrap(), read.uint());
                    out.1.push((code, state == Some(1)));
                }
            }
            out
        }

        fn me(&self) -> &Keyboard {
            self.f.app.widget::<Keyboard>(self.kb).unwrap()
        }

        /// The ring, if it shows.
        fn ring(&self) -> Option<Rect> {
            let ring = self.me().pad.ring;
            let shown = self.f.app.component::<LayoutStyle>(ring).unwrap().display;
            (shown != Display::Hidden)
                .then(|| self.f.app.component::<ComputedLayout>(ring).unwrap().rect)
        }

        /// The key the ring is around.
        fn on(&self) -> String {
            let ring = middle(self.ring().expect("the ring shows"));
            let me = self.me();
            let key = me.keys[me.current_view].iter().find(|k| {
                let r = self.f.app.component::<ComputedLayout>(k.node).unwrap().rect;
                !k.hidden && r.contains(ring)
            });
            match key.map(|k| &k.action) {
                Some(KeyAction::EmitText(t)) => t.clone(),
                Some(KeyAction::EmitKeysym(ks)) => {
                    keysym_text(*ks).unwrap_or_else(|| format!("{ks:?}"))
                }
                other => format!("{other:?}"),
            }
        }

        /// Move to the key typing `text`, along the rows.
        fn go_to(&mut self, text: &str) {
            for d in [Down, Down, Down, Up, Up, Up, Up] {
                for _ in 0..12 {
                    if self.on() == text {
                        return;
                    }
                    self.go(Right);
                }
                self.go(d);
            }
            panic!("no key {text}");
        }
    }

    fn keyboard(app: &mut App) -> NodeId {
        app.widgets::<Keyboard>().map(|(id, _)| id).next().unwrap()
    }

    #[test]
    fn the_highlight_starts_mid_keys_and_types_what_it_is_on() {
        let mut r = Rig::shown();
        let first = r.on();
        assert!(first.chars().all(char::is_alphabetic), "{first}");
        r.tap(PadKey::Highlighted);
        assert_eq!(r.sent(), (first, vec![]));
        r.go_to("h");
        r.key(PadKey::Highlighted, true);
        // Moved on with it still down: typed, once.
        r.go(Right);
        r.key(PadKey::Highlighted, false);
        assert_eq!(r.sent().0, "h");
        assert_eq!(r.on(), "j");
    }

    #[test]
    fn a_touch_hides_the_highlight_and_the_next_use_only_shows_it() {
        let mut r = Rig::shown();
        let at = r.on();
        r.f.app.emit(HideHighlight, r.kb);
        r.settle();
        assert_eq!(r.ring(), None);
        r.tap(PadKey::Highlighted);
        assert_eq!(r.sent().0, "", "not a key that wasn't seen");
        assert_eq!(r.on(), at);
        // Brought up by touch, there is none.
        let mut r = Rig::new();
        r.f.app.set_keyboard_visibility(true);
        r.settle();
        assert_eq!(r.ring(), None);
    }

    #[test]
    fn buttons_press_the_keys_they_name() {
        let mut r = Rig::shown();
        r.key(PadKey::Backspace, true);
        assert_eq!(r.sent().1, [(BACKSPACE, true)], "held, for its repeat");
        r.key(PadKey::Backspace, false);
        assert_eq!(r.sent().1, [(BACKSPACE, false)]);
        r.tap(PadKey::Enter);
        assert_eq!(r.sent().1, [(ENTER, true), (ENTER, false)]);
        r.tap(PadKey::Space);
        assert_eq!(r.sent().0, " ");
        r.say(KeysIntent::CaretLeft);
        assert_eq!(r.sent().1, [(LEFT, true), (LEFT, false)]);
        // Shift, for one letter, even while still held.
        r.go_to("h");
        r.key(PadKey::Shift, true);
        r.tap(PadKey::Highlighted);
        r.key(PadKey::Shift, false);
        r.tap(PadKey::Highlighted);
        assert_eq!(r.sent().0, "Hh");
        r.tap(PadKey::Shift);
        r.tap(PadKey::Shift);
        assert_eq!(r.f.app.resource::<Shift>().state(), ShiftState::Locked);
    }

    #[test]
    fn hiding_the_keys_lets_go_of_a_held_one() {
        let mut r = Rig::shown();
        r.key(PadKey::Backspace, true);
        r.f.app.set_keyboard_visibility(false);
        r.settle();
        assert_eq!(r.sent().1, [(BACKSPACE, true), (BACKSPACE, false)]);
        r.key(PadKey::Backspace, false);
        assert_eq!(r.sent().1, []);
        assert_eq!(r.ring(), None);
    }

    #[test]
    fn a_held_key_opens_its_accents() {
        let mut r = Rig::shown();
        r.go_to("e");
        r.key(PadKey::Highlighted, true);
        r.long_press();
        r.go(Right);
        r.go(Right);
        let row = r.me().tracker.choices().cloned().expect("the row");
        let picked = row.choices[row.highlighted.unwrap()].clone();
        assert_ne!(picked, row.choices[0]);
        r.key(PadKey::Highlighted, false);
        assert_eq!(r.sent().0, picked);
        assert_eq!(r.on(), "e");
        // Back closes them only, and what is let go of then types nothing.
        r.key(PadKey::Highlighted, true);
        r.long_press();
        r.say(KeysIntent::Back);
        r.key(PadKey::Highlighted, false);
        assert_eq!(r.sent().0, "");
        assert!(are_keys_visible(&r.f.app));
        r.say(KeysIntent::Back);
        assert!(!are_keys_visible(&r.f.app));
    }

    #[test]
    fn another_page_keeps_the_highlight_where_it_was() {
        let mut r = Rig::shown();
        r.go_to("q");
        r.go(Down);
        r.go(Down);
        r.go(Down);
        let before = r.ring().unwrap();
        r.tap(PadKey::Highlighted);
        assert_eq!(r.me().views[r.me().current_view].name, "symbols");
        assert_eq!(r.ring().unwrap(), before);
        // And that page has no Shift to press.
        r.tap(PadKey::Shift);
        assert_eq!(r.f.app.resource::<Shift>().state(), ShiftState::Off);
    }

    #[test]
    fn up_from_the_keys_is_the_suggestions() {
        let mut r = Rig::shown();
        let words = ["hello", "help"];
        let labels = || {
            words
                .iter()
                .map(|w| Some(BarLabel::Word(w.to_string())))
                .collect()
        };
        let e = SuggestionsChanged {
            shown: true,
            labels: labels(),
            emoji: true,
        };
        r.f.app.emit(e, r.kb);
        let bar = r.me().bar;
        r.f.app.emit(BarFeedback::Show(labels()), bar);
        r.settle();
        for _ in 0..4 {
            r.go(Up);
        }
        let ring = middle(r.ring().unwrap());
        let cells = r.f.app.widget::<SuggestionBar>(bar).unwrap().cells();
        let on = cells.iter().position(|c| {
            let r = r.f.app.component::<ComputedLayout>(*c).unwrap().rect;
            r.contains(ring)
        });
        assert!(on.is_some_and(|i| i < words.len()), "{on:?}");
        r.go(Down);
        assert!(!r.on().is_empty());
    }

    #[test]
    fn the_keys_have_the_pad_where_there_is_something_to_type_into() {
        let mut r = Rig::shown();
        let app = &mut r.f.app;
        assert!(keys_take_pad(app), "over an app");
        let root = app.root();
        let window = app.spawn(root, window()).id();
        app.resource_mut::<KeyboardWindow>().0 = Some(window);
        assert!(!keys_take_pad(app), "a screen, with no field");
        let font = app
            .resource_mut::<Atlas>()
            .add_font(assets::fonts::GEIST_MONO)
            .unwrap();
        let field = app.spawn(window, input(font)).id();
        app.resource_mut::<KeyboardFocus>().focus(field);
        app.tick();
        assert!(keys_take_pad(app));
        app.set_keyboard_visibility(false);
        assert!(!keys_take_pad(app));
    }
}
