//! The lock screen, in one lock window: the status bar across the top, and
//! under it the glance screen (the time and date, a swipe up; see
//! [`glance`]) or the entry: the method's switch and a padlock ([`top`]),
//! what is asked, the PIN's dashes ([`numpad`]) or the [`field`], a line
//! under them ([`note`]), and the numpad or the keyboard along the bottom.
//!
//! It shows a [`ViewModel`]; the state lives in
//! [`Unlock`](crate::unlock::Unlock), and input goes back to it as
//! [`UserInput`] signals, from the swipe up, the numpad, the bar and a
//! hardware keyboard alike. The field types as any app's does, the
//! on-screen keyboard's included.
//!
//! The status bar and the keyboard's keys are the shell's own, moved in
//! while locked (see [`slots`]).

mod field;
mod glance;
mod layout;
mod note;
mod numpad;
mod swipe;
mod top;

use std::time::Instant;

use mecha_wayland::mechanix_widgets::prelude::{Button, Text, TextContextExt, text};
use mecha_wayland::prelude::*;
use osd::osd::Osd;
use power_menu::{OpenPowerMenu, PowerMenu, PowerMenuClosed};
use prompt::picker::{
    ClosePicker, PickerClosed, PickerDismissed, PickerSelected, PickerSheet, PickerSheetBuilder,
};
use prompt::sheet::HEADER_ICON;
use screen::OrientationChanged;

use self::field::{Field, FieldBuilder, FieldState};
use self::layout::layout;
use self::numpad::Numpad;
use self::swipe::SwipeUp;
use crate::auth::Method;
use crate::greeter::PickerChoices;
use crate::unlock::UserInput;

/// Which input the method in use takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Entry {
    /// The PIN, on the numpad, as dashes.
    Pin,
    /// Anything else, in the field: masked if `secret`.
    Password { secret: bool },
    /// No methods configured: the swipe up unlocks.
    Unlock,
    /// Nothing to answer: starting, or no method left.
    #[default]
    None,
}

/// Where the answer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    /// Keys are taken. `wrong`: the last answer was.
    Open { wrong: bool },
    /// The answer is being checked.
    Checking,
    /// The answer was wrong, and a failure delay runs.
    Refused,
    /// The PIN's wait, until `until`.
    Held { until: Instant },
}

impl Default for State {
    fn default() -> Self {
        State::Open { wrong: false }
    }
}

impl State {
    /// Keys are taken.
    fn typing(self) -> bool {
        matches!(self, State::Open { .. })
    }

    /// An answer is out (checked, or its failure delay): the other method
    /// can't be switched to until it's back. A wait doesn't stop the switch.
    fn answering(self) -> bool {
        matches!(self, State::Checking | State::Refused)
    }
}

/// How a line under the entry reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Plain,
    Error,
    /// Worth noticing, not wrong: Caps Lock.
    Accent,
}

/// The line under the entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ViewModel {
    /// The entry shows; otherwise the glance screen.
    pub expanded: bool,
    pub entry: Entry,
    /// What is asked, if anything.
    pub title: Option<String>,
    pub typed: usize,
    /// How many dashes the PIN shows: none until its status says.
    pub pin_digits: usize,
    pub message: Option<Notice>,
    pub state: State,
    /// A whole PIN sends itself: the arrow has nothing to do.
    pub auto_submit: bool,
    /// The keyboard's keys show: its field raised them, and they weren't
    /// hidden since.
    pub keyboard: bool,
    /// The method to switch to, if there is another.
    pub switch: Option<Method>,
    /// The greeter's account and session choices, while there is another
    /// to pick.
    pub greeter: PickerChoices,
}

/// Show `model` in `view`.
pub(crate) fn show(app: &mut App, view: NodeId, model: ViewModel) {
    app.emit(Show(model), view);
}

#[derive(Clone)]
struct Show(ViewModel);
impl Event for Show {}

/// Labels: what is asked, the bar's.
const LABEL: f32 = 12.0;
/// The line under the entry.
const NOTE: f32 = 13.0;
/// The PIN's wait, counting down.
const CLOCK: f32 = 32.0;
/// Around the entry's top bar and the glance screen.
pub(super) const EDGE: f32 = 16.0;
/// The view's, and the numpad keys'.
pub(super) const BACKGROUND: Color = Color::BLACK;

/// The view's icons, loaded once.
#[derive(Clone, Copy)]
struct Icons {
    /// The padlock in the top bar.
    lock: SpriteId,
    /// The greeter's user and session pickers.
    user: SpriteId,
    desktop: SpriteId,
    /// The picker sheet's header close and radio icons.
    close: SpriteId,
    radio_selected: SpriteId,
    radio_unselected: SpriteId,
    /// The swipe hint's arrow, as tall as its words.
    up: SpriteId,
    /// The field's eye: what a press does.
    show: SpriteId,
    hide: SpriteId,
    /// The numpad's.
    backspace: SpriteId,
    submit: SpriteId,
}
impl Resource for Icons {}

pub(crate) fn install(app: &mut App) {
    // The OSD is built with the view, before any audio backend is
    // necessarily up; unavailable is the right initial state.
    app.init_resource::<mecha_pulseaudio::VolumeState>();
    let icons = {
        let mut atlas = app.resource_mut::<Atlas>();
        let mut load = |svg, size, what| {
            atlas
                .insert_svg(svg, size)
                .unwrap_or_else(|e| panic!("the {what} icon loads: {e:?}"))
        };
        Icons {
            lock: load(assets::icons::LOCK, 18, "lock"),
            user: load(assets::icons::USER, 40, "user"),
            desktop: load(assets::icons::DESKTOP, 40, "desktop"),
            close: load(assets::icons::CLEAR, HEADER_ICON, "close"),
            radio_selected: load(assets::icons::RADIO, 24, "radio"),
            radio_unselected: load(assets::icons::RADIO_UNSELECTED, 24, "radio-unselected"),
            up: load(assets::icons::ARROW_UP, LABEL as u32, "arrow-up"),
            show: load(assets::icons::EYE, 20, "eye"),
            hide: load(assets::icons::EYE_SLASH, 20, "eye-slash"),
            backspace: load(assets::icons::BACKSPACE, 20, "backspace"),
            submit: load(assets::icons::ARROW_RIGHT, 20, "arrow-right"),
        }
    };
    app.insert_resource(icons);
}

/// Spawn the lock screen in `window`, as its one child.
pub(crate) fn spawn(app: &mut App, window: NodeId) -> NodeId {
    // The shell's OSD and power menu, moved into the view by the lock
    // (see `slots`).
    let osd = osd::layer_osd(app).map(|(_, osd)| osd);
    let power_menu = power_menu::layer_menu(app).map(|(_, menu)| menu);
    app.spawn(
        window,
        LockViewBuilder {
            window,
            osd,
            power_menu,
        },
    )
    .id()
}

/// Where `view` takes the status bar, the keyboard's keys, the OSD and
/// the power menu.
pub(crate) fn slots(app: &App, view: NodeId) -> (NodeId, NodeId, NodeId, NodeId) {
    let parts = app.widget::<LockView>(view).expect("a lock view").parts;
    (
        parts.status.id(),
        parts.keyboard.id(),
        parts.osd.id(),
        parts.power.id(),
    )
}

struct LockViewBuilder {
    window: NodeId,
    osd: Option<Handle<Osd>>,
    power_menu: Option<Handle<PowerMenu>>,
}
impl Build for LockViewBuilder {
    type Widget = LockView;
}

/// The view's nodes. Handles are copies, so a handler takes them all at
/// once with `ctx.me().parts`.
#[derive(Clone, Copy)]
struct Parts {
    /// Where the status bar goes (see [`slots`]).
    status: Handle<Div>,
    /// The entry, under the glance screen: out of the focus's reach while
    /// that shows.
    entry: Handle<Div>,
    /// Around the glance screen, as large: what hides when it's gone, and
    /// what scrolls to move it with the finger.
    slider: Handle<Div>,
    switch: Handle<Button>,
    /// The greeter's account and session picker triggers.
    account: Handle<Div>,
    account_icon: Handle<Icon>,
    account_name: Handle<Text>,
    session: Handle<Div>,
    session_icon: Handle<Icon>,
    padlock: Handle<Icon>,
    /// What is asked and the answer so far, then the numpad: a column in
    /// portrait, a row in landscape.
    content: Handle<Div>,
    /// What is asked, the answer so far and the line under it.
    main: Handle<Div>,
    title: Handle<Text>,
    /// The PIN's wait, counting down where the dashes were.
    clock: Handle<Text>,
    /// The PIN's dashes' row.
    dashes: Handle<Div>,
    field: Handle<Field>,
    /// The field's input, which takes the keyboard focus.
    input: Handle<Input>,
    note: Handle<Text>,
    numpad: Numpad,
    /// Where the keyboard's keys go (see [`slots`]).
    keyboard: Handle<Div>,
    /// Where the OSD goes (see [`slots`]): over the entry, under the
    /// picker and the power menu.
    osd: Handle<Div>,
    /// Where the power menu goes (see [`slots`]): over everything.
    power: Handle<Div>,
}

/// The status bar across the top and the glance screen under it, or the
/// entry (see [`layout`](mod@layout)).
struct LockView {
    window: NodeId,
    parts: Parts,
    /// Reusable bottom-sheet overlay for greeter user / session selection.
    picker: Handle<PickerSheet>,
    picker_open: bool,
    power_menu_open: bool,
    /// The shell's volume OSD, moved into the view (see `parts.osd`):
    /// none when `OsdModule` is not installed.
    osd: Option<Handle<Osd>>,
    shown: ViewModel,
    /// A dash per digit the PIN has, in the dashes' row.
    dashes: Vec<Handle<Div>>,
    /// The glance screen's swipe up.
    swipe: SwipeUp,
    /// The window's size, from its last `Resized`.
    size: Size,
    /// The PIN's wait's next whole second.
    countdown: TimerId,
}

impl LockView {
    /// Whether the field takes the answer now.
    fn field_shown(&self) -> bool {
        self.shown.expanded && matches!(self.shown.entry, Entry::Password { .. })
    }

    /// The field takes typing: shown, no answer being checked, and no
    /// overlay (picker or power menu) open over it. The focus, the keys and
    /// the field's being enabled all follow this, changing in the same frame.
    fn typing(&self) -> bool {
        self.field_shown() && self.shown.state.typing() && !self.interaction_open()
    }

    /// An overlay owns the view: the greeter's picker or the power menu.
    fn interaction_open(&self) -> bool {
        self.picker_open || self.power_menu_open
    }

    /// The keyboard's keys show: the field takes typing, and the keyboard
    /// is up for it. Not the keyboard's word alone: that comes back from
    /// the compositor only after the field has gone.
    fn keys_shown(&self) -> bool {
        self.typing() && self.shown.keyboard
    }

    /// The glance screen shows: the swipe up leaves it. With no method
    /// there is nothing else to show.
    fn glancing(&self) -> bool {
        !self.shown.expanded || self.shown.entry == Entry::Unlock
    }
}

/// A label: small, in the theme's muted colour.
fn label(s: &mut Spawner<'_, LockView>, parent: Handle<Div>, size: f32) -> Handle<Text> {
    s.spawn(
        parent,
        text("")
            .size(size)
            .color(ColorRole::OnSurfaceVariant)
            .wrap(TextWrap::Word)
            .align(TextAlign::Center)
            .style(LayoutStyle::default().max_width(percent(100.0))),
    )
}

impl Widget for LockView {
    type Builder = LockViewBuilder;

    fn build(b: LockViewBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .column()
            .size(percent(100.0), percent(100.0));
        // Black, as the status bar across its top and the lock windows are.
        *s.component_mut::<Paint>(me).unwrap() = Paint::Quad(Quad::new(BACKGROUND));

        // The status bar, as on the desktop: the same one, moved in here.
        let status = s.spawn(
            me,
            div().style(LayoutStyle::default().width(percent(100.0)).shrink(0.0)),
        );
        // Under it, the entry, and over the entry the glance screen.
        let stage = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .relative()
                    .width(percent(100.0))
                    .grow(1.0)
                    .min_height(px(0.0)),
            ),
        );
        let entry = s.spawn(
            stage,
            div().style(
                LayoutStyle::default()
                    .column()
                    .size(percent(100.0), percent(100.0)),
            ),
        );
        let top::Top {
            switch,
            account,
            account_icon,
            account_name,
            session,
            session_icon,
            padlock,
        } = top::spawn(s, entry);
        let content = s.spawn(entry, div());
        let main = s.spawn(content, div());
        let title = label(s, main, LABEL);
        let clock = s.spawn(
            main,
            text("")
                .size(CLOCK)
                .color(ColorRole::OnSurface)
                .style(LayoutStyle::default().hidden()),
        );
        let dashes = numpad::spawn_dashes(s, main);
        let field = s.spawn(main, FieldBuilder);
        let input = s.widget::<Field>(field).expect("the field").input;
        let note = label(s, main, NOTE);
        let numpad = numpad::spawn(s, content);
        // The keyboard's keys: as tall as they are, and nothing while the
        // keyboard hides them.
        let keyboard = s.spawn(
            entry,
            div().style(LayoutStyle::default().width(percent(100.0)).shrink(0.0)),
        );
        let slider = glance::spawn(s, stage);
        // Where the shell's OSD goes while locked (see `slots`): the
        // compositor draws only lock surfaces then, so the layer OSD
        // moves in, as the status bar and keys do.
        let osd = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .absolute()
                    .inset(Insets::all(px(0.0)))
                    .size(percent(100.0), percent(100.0)),
            ),
        );
        let icons = *s.resource::<Icons>();
        let picker = s.spawn(
            me,
            PickerSheetBuilder::new(icons.close, icons.radio_selected, icons.radio_unselected),
        );
        // Where the shell's power menu goes while locked (see `slots`):
        // over everything, as its own window is unlocked.
        let power = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .absolute()
                    .inset(Insets::all(px(0.0)))
                    .size(percent(100.0), percent(100.0)),
            ),
        );
        let power_menu = b.power_menu;
        if let Some(menu) = power_menu {
            s.on::<OpenPowerMenu>(menu, |ctx, _| {
                if !ctx.me().power_menu_open {
                    ctx.me().power_menu_open = true;
                    sync_interaction(ctx, false);
                }
            });
            s.on::<PowerMenuClosed>(menu, |ctx, _| {
                if ctx.me().power_menu_open {
                    ctx.me().power_menu_open = false;
                    sync_interaction(ctx, false);
                }
            });
        }

        // A hardware keyboard: the field has the keyboard focus while it
        // shows; otherwise the window has it, and keys are PIN input.
        s.on::<KeyPress>(b.window, |ctx, e| key(ctx, &e.meaning));
        s.on::<KeyRepeat>(b.window, |ctx, e| key(ctx, &e.meaning));
        s.on::<Reach>(me, |ctx, _| reach(ctx));
        // Back, when no picker or power menu took it.
        s.on::<NavBack>(b.window, |ctx, _| ctx.signal(UserInput::Collapse));
        // Focus navigation left the field, still open: the window has the
        // keys again, so typing on goes back to it (see `key`).
        s.on::<InputFocus>(input, |ctx, e| {
            if !e.focused && ctx.me().typing() {
                let window = ctx.me().window;
                let mut focus = ctx.resource_mut::<KeyboardFocus>();
                if focus.focused().is_none() {
                    focus.focus(window);
                }
            }
        });
        // The swipe measures against the window.
        s.on::<Resized>(b.window, |ctx, e| ctx.me().size = e.size);
        s.on::<OrientationChanged>(me, |ctx, _| layout(ctx));
        s.on::<Show>(me, |ctx, e| apply(ctx, &e.0));
        // Any touch dismisses the volume OSD, wherever it lands.
        s.on::<Press>(me, |ctx, _| hide_osd(ctx));
        s.on::<PickerSelected>(picker, |ctx, e| {
            ctx.me().picker_open = false;
            sync_interaction(ctx, false);
            match e.tag {
                top::PICK_ACCOUNT => ctx.signal(UserInput::SelectAccount(e.index)),
                top::PICK_SESSION => ctx.signal(UserInput::SelectSession(e.index)),
                _ => {}
            }
        });
        // Dismissing a picker by its scrim is cancelling it, here.
        s.on::<PickerClosed>(picker, |ctx, _| picker_done(ctx));
        s.on::<PickerDismissed>(picker, |ctx, _| picker_done(ctx));
        let countdown = note::add_countdown(s);

        LockView {
            window: b.window,
            parts: Parts {
                status,
                entry,
                slider,
                switch,
                account,
                account_icon,
                account_name,
                session,
                session_icon,
                padlock,
                content,
                main,
                title,
                clock,
                dashes,
                field,
                input,
                note,
                numpad,
                keyboard,
                osd,
                power,
            },
            picker,
            picker_open: false,
            power_menu_open: false,
            osd: b.osd,
            shown: ViewModel::default(),
            dashes: Vec::new(),
            swipe: SwipeUp::default(),
            size: Size::ZERO,
            countdown,
        }
    }
}

/// A key the field doesn't take: PIN input, or a password's, typed on the
/// glance screen or with the focus moved off the field, which goes into the
/// field and gives it the focus.
///
/// Enter and Space press the button with the focus ring, if one has it;
/// otherwise Enter submits. Typing a digit hides the ring, so after one
/// Enter submits again.
fn key(ctx: &mut Context<'_, LockView>, meaning: &KeyMeaning) {
    if ctx.me().interaction_open() {
        return;
    }
    if matches!(
        meaning,
        KeyMeaning::Enter | KeyMeaning::Text(_) | KeyMeaning::Backspace
    ) {
        hide_osd(ctx);
    }
    // Focus navigation presses the button.
    let presses = match meaning {
        KeyMeaning::Enter => true,
        KeyMeaning::Text(t) => t == " ",
        _ => false,
    };
    if presses && ringed(ctx) {
        return;
    }
    let (glancing, m) = (ctx.me().glancing(), &ctx.me().shown);
    let to_field = matches!(m.entry, Entry::Password { .. }) && m.state.typing();
    let input = match meaning {
        // Focus navigation's there: see `reach`.
        KeyMeaning::Enter if glancing => return,
        KeyMeaning::Enter => UserInput::Submit,
        KeyMeaning::Text(t) if t.chars().all(|c| !c.is_control()) => {
            if to_field {
                send_to_field(ctx, meaning);
            }
            UserInput::Text(t.clone())
        }
        KeyMeaning::Backspace => {
            if to_field {
                send_to_field(ctx, meaning);
            }
            UserInput::Backspace
        }
        _ => return,
    };
    ctx.signal(input);
}

/// The user navigates, by keys or a gamepad. On the glance screen there is
/// nothing to move to or press, so it reaches for the lock, as the swipe up
/// does.
pub(crate) fn on_intent(app: &mut App, intent: &NavIntent) {
    if matches!(intent, NavIntent::Back | NavIntent::Menu) {
        return;
    }
    let Some(window) = app.resource::<KeyboardWindow>().0 else {
        return;
    };
    let view = app.widgets::<LockView>().find(|(_, v)| v.window == window);
    if let Some(view) = view.map(|(id, _)| id) {
        app.emit(Reach, view);
    }
}

#[derive(Clone, Copy)]
struct Reach;
impl Event for Reach {}

fn reach(ctx: &mut Context<'_, LockView>) {
    if ctx.me().interaction_open() || !ctx.me().glancing() {
        return;
    }
    hide_osd(ctx);
    // Without a method, it unlocks.
    let input = if ctx.me().shown.entry == Entry::Unlock {
        UserInput::Submit
    } else {
        UserInput::Expand
    };
    ctx.signal(input);
}

/// Type `meaning` into the field, and the rest after it.
fn send_to_field(ctx: &mut Context<'_, LockView>, meaning: &KeyMeaning) {
    let input = ctx.me().parts.input;
    if ctx.me().typing() {
        focus(ctx);
    }
    let (meaning, modifiers) = (meaning.clone(), Modifiers::default());
    ctx.emit(KeyPress { meaning, modifiers }, input.id());
}

/// Whether the focus ring shows on something in the entry. Not under the
/// glance screen, where the focus may still be until the next layout.
fn ringed(ctx: &mut Context<'_, LockView>) -> bool {
    let (window, glancing) = {
        let v = ctx.me();
        (v.window, v.glancing())
    };
    let focus = ctx.resource::<NavFocus>();
    !glancing && focus.is_visible() && focus.focused(window).is_some()
}

/// Dismiss the volume OSD immediately (a touch or a key takes over).
fn hide_osd(ctx: &mut Context<'_, LockView>) {
    if let Some(osd) = ctx.me().osd
        && let Some(mut osd) = ctx.at(osd)
    {
        osd.set_display(Display::Hidden);
    }
}

/// Keyboard focus: the field while it takes typing, else the window, whose
/// keys are PIN input or open the field.
fn focus(ctx: &mut Context<'_, LockView>) {
    let (window, input, typing) = {
        let v = ctx.me();
        (v.window, v.parts.input, v.typing())
    };
    ctx.emit(InputFocus { focused: typing }, input.id());
    let target = if typing { input.id() } else { window };
    ctx.resource_mut::<KeyboardFocus>().focus(target);
}

/// What the field should show, given the current interaction state.
fn field_state(ctx: &mut Context<'_, LockView>, clear: bool) -> FieldState {
    let me = ctx.me();
    let m = &me.shown;
    let shown = me.field_shown();
    let typing = me.typing();
    let secret = matches!(m.entry, Entry::Password { secret: true });
    let error = m.message.as_ref().is_some_and(|n| n.tone == Tone::Error);
    FieldState {
        shown,
        typing,
        secret,
        error,
        clear,
    }
}

/// A picker closed or was dismissed: the lock takes its input back.
fn picker_done(ctx: &mut Context<'_, LockView>) {
    if ctx.me().picker_open {
        ctx.me().picker_open = false;
        sync_interaction(ctx, false);
    }
}

/// Bring the field, the layout and the keyboard focus in line with the
/// current interaction state (picker or power menu open). `clear` empties
/// the field's answer as it goes, e.g. when the greeter's account changes.
fn sync_interaction(ctx: &mut Context<'_, LockView>, clear: bool) {
    let field = ctx.me().parts.field.id();
    let state = field_state(ctx, clear);
    ctx.emit(state, field);
    layout(ctx);
    focus(ctx);
}

fn apply(ctx: &mut Context<'_, LockView>, m: &ViewModel) {
    let was_typing = ctx.me().shown.state.typing();
    let old = std::mem::replace(&mut ctx.me().shown, m.clone());
    let account_changed = old.greeter.account != m.greeter.account;
    if ctx.me().glancing() && ctx.me().picker_open {
        let picker = ctx.me().picker;
        ctx.emit(ClosePicker, picker);
    }
    let p = ctx.me().parts;
    let group = if ctx.me().glancing() {
        NavGroup::inert()
    } else {
        NavGroup::geometric()
    };
    if let Some(mut entry) = ctx.at(p.entry) {
        entry.component_mut::<NavGroup>().unwrap().set_if_neq(group);
    }

    ctx.at(p.title)
        .unwrap()
        .set_text(m.title.as_deref().unwrap_or_default().to_uppercase());
    note::sync(ctx);
    numpad::sync(ctx);
    top::sync(ctx);
    // The field: emptied once its answer is checked, having shown it,
    // disabled, meanwhile; and when the greeter switches account.
    let clear = account_changed || (!was_typing && m.state.typing());
    let state = field_state(ctx, clear);
    ctx.emit(state, p.field.id());

    let shape = |m: &ViewModel| (m.expanded, m.entry, m.state.typing(), m.keyboard);
    if shape(&old) != shape(m) {
        layout(ctx);
        focus(ctx);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn rect(app: &App, id: impl Into<NodeId>) -> Rect {
        app.component::<ComputedLayout>(id).unwrap().rect
    }

    fn show_and_settle(app: &mut App, view: NodeId, m: ViewModel) {
        show(app, view, m);
        for _ in 0..3 {
            app.tick();
        }
    }

    fn picker_shown(app: &App, picker: Handle<PickerSheet>) -> bool {
        app.component::<LayoutStyle>(picker.id()).unwrap().display != Display::Hidden
    }

    fn text_of(app: &App, h: Handle<Text>) -> String {
        use mecha_wayland::mechanix_widgets::NativeText;
        let native = app.widget::<Text>(h).unwrap().native();
        app.widget::<NativeText>(native)
            .unwrap()
            .props
            .string
            .clone()
    }

    /// The PIN entry in a window `w`×`h`: the window, and the view.
    fn pin_entry(w: f32, h: f32) -> (App, NodeId, NodeId) {
        use mecha_wayland::mechanix_widgets::prelude::FontBook;
        let mut app = App::new();
        app.add_module(LayoutModule)
            .add_module(PaintModule)
            .add_module(WindowModule)
            .add_module(InteractivityModule)
            .add_module(AnimationModule)
            .add_module(ScrollModule)
            .add_module(NavigationModule)
            .add_module(screen::OrientationModule)
            .add_module(MechanixTheme::dark())
            .add_module(RingModule::default())
            .add_module(TimerModule);
        let mut atlas = Atlas::new();
        let font = atlas.add_font(assets::fonts::GEIST_MONO).unwrap();
        app.insert_resource(atlas);
        app.insert_resource(FontBook::new(font));
        install(&mut app);
        // The shell's OSD and power menu, as both mains install them:
        // the lock takes them in.
        app.register_component::<Role>()
            .add_module(osd::OsdModule)
            .add_module(power_menu::PowerMenuModule::default());
        app.tick();
        let window = app.spawn(
            app.root(),
            window().layout(LayoutStyle::default().column().size(px(w), px(h))),
        );
        let window = window.id();
        let view = spawn(&mut app, window);
        // Twice: the first layout says the orientation, which lays out
        // again.
        for _ in 0..2 {
            show_and_settle(&mut app, view, pin_model());
        }
        (app, window, view)
    }

    /// The PIN asked for, two digits in, after a wrong one.
    fn pin_model() -> ViewModel {
        ViewModel {
            expanded: true,
            entry: Entry::Pin,
            title: Some("Enter PIN".into()),
            typed: 2,
            pin_digits: 4,
            message: Some(Notice {
                text: "Incorrect PIN. 2 attempts left.".into(),
                tone: Tone::Error,
            }),
            switch: Some(Method::Password),
            ..ViewModel::default()
        }
    }

    /// The password asked for, with the field open.
    fn password_model() -> ViewModel {
        ViewModel {
            expanded: true,
            entry: Entry::Password { secret: true },
            title: Some("Enter password".into()),
            switch: Some(Method::Pin),
            ..ViewModel::default()
        }
    }

    #[test]
    fn the_password_stays_reachable_through_the_pins_wait() {
        let (mut app, _, view) = pin_entry(393.0, 451.0);
        let switch = app.widget::<LockView>(view).unwrap().parts.switch;
        let waiting = ViewModel {
            state: State::Held {
                until: Instant::now() + Duration::from_secs(60),
            },
            ..pin_model()
        };
        show_and_settle(&mut app, view, waiting);
        assert!(!app.widget::<Button>(switch.id()).unwrap().is_disabled());
        let checking = ViewModel {
            state: State::Checking,
            ..pin_model()
        };
        show_and_settle(&mut app, view, checking);
        assert!(app.widget::<Button>(switch.id()).unwrap().is_disabled());
    }

    /// Phones, small to large, and handhelds' landscape screens.
    const SCREENS: [(f32, f32); 6] = [
        (320.0, 568.0),
        (360.0, 640.0),
        (393.0, 851.0),
        (480.0, 1040.0),
        (960.0, 540.0),
        (1280.0, 720.0),
    ];

    #[test]
    fn the_pin_entry_fits_every_screen() {
        for (w, h) in SCREENS {
            let (app, window, view) = pin_entry(w, h);
            let p = app.widget::<LockView>(view).unwrap().parts;
            let pad = p.numpad.pad;
            let screen = rect(&app, window);
            let pad_r = rect(&app, pad);
            let at = format!("{w}x{h}");
            assert!(
                pad_r.x() >= screen.x()
                    && pad_r.right() <= screen.right() + 0.5
                    && pad_r.bottom() <= screen.bottom() + 0.5,
                "{at}: the numpad leaves the screen: {pad_r:?}"
            );
            if w > h {
                assert!(
                    pad_r.x() >= screen.width() / 2.0 - 0.5 && pad_r.width() <= 480.5,
                    "{at}: the numpad isn't in the right half: {pad_r:?}"
                );
            } else {
                assert!(
                    (pad_r.width() - screen.width()).abs() < 0.5,
                    "{at}: the numpad isn't edge to edge: {pad_r:?}"
                );
            }
            for row in app.children(pad).unwrap() {
                let h = rect(&app, *row).height();
                assert!(
                    (43.5..=72.5).contains(&h),
                    "{at}: a row {h} tall, outside 44..=72"
                );
            }
            // Every key, and the face inside it, a third of the row's width
            // and all of its height.
            for (_, key) in p.numpad.keys {
                let face = app.children(key.id()).unwrap()[0];
                for r in [rect(&app, key.id()), rect(&app, face)] {
                    assert!(
                        (r.width() - pad_r.width() / 3.0).abs() < 2.0,
                        "{at}: a key {} wide in a pad {} wide",
                        r.width(),
                        pad_r.width()
                    );
                    assert!(r.height() >= 43.5, "{at}: a key {} tall", r.height());
                }
            }
            // What is asked and the line under it: on screen, clear of the
            // pad (above it in portrait, beside it in landscape).
            for node in [p.title.id(), p.note.id(), p.dashes.id()] {
                let r = rect(&app, node);
                assert!(r.height() > 0.0, "{at}: {node:?} has no height");
                assert!(
                    r.y() >= screen.y() && r.bottom() <= screen.bottom(),
                    "{at}: {node:?} off screen: {r:?}"
                );
                let clear = if w > h {
                    r.right() <= pad_r.x() + 0.5
                } else {
                    r.bottom() <= pad_r.y() + 0.5
                };
                assert!(clear, "{at}: {node:?} {r:?} overlaps the pad {pad_r:?}");
            }
        }
    }

    #[test]
    fn greeter_icons_open_picker_sheets_and_select_choices() {
        #[derive(Default)]
        struct Inputs(Vec<String>);
        impl Resource for Inputs {}

        let (mut app, window, view) = pin_entry(393.0, 451.0);
        app.init_resource::<Inputs>();
        app.system(|app: &mut App, e: &UserInput| {
            let entry = match e {
                UserInput::SelectAccount(i) => format!("account:{i}"),
                UserInput::SelectSession(i) => format!("session:{i}"),
                _ => return,
            };
            app.resource_mut::<Inputs>().0.push(entry);
        });

        let model = ViewModel {
            expanded: true,
            entry: Entry::Password { secret: true },
            title: Some("Enter password for mecha".into()),
            greeter: PickerChoices {
                accounts: vec!["mecha".into(), "guest".into()],
                account: 0,
                account_name: "mecha".into(),
                sessions: vec![
                    ("mechanix".into(), "Mechanix".into()),
                    ("sway".into(), "Sway".into()),
                ],
                session: 0,
            },
            ..ViewModel::default()
        };
        show_and_settle(&mut app, view, model.clone());

        let (p, picker) = {
            let lv = app.widget::<LockView>(view).unwrap();
            (lv.parts, lv.picker)
        };
        assert_eq!(
            app.component::<LayoutStyle>(p.switch).unwrap().display,
            Display::Hidden
        );
        assert_eq!(
            app.component::<LayoutStyle>(p.account).unwrap().display,
            Display::Flex
        );
        assert_eq!(
            app.component::<LayoutStyle>(p.session).unwrap().display,
            Display::Flex
        );
        assert_eq!(
            app.resource::<KeyboardFocus>().focused(),
            Some(p.input.id())
        );

        let click = |app: &mut App, target: NodeId| {
            app.emit(
                Clicked {
                    contact: Some(ContactId::Mouse),
                    position: Point::default(),
                },
                target,
            );
            app.flush();
            app.tick();
        };

        // Tap the user icon: opens picker and blurs the password field.
        click(&mut app, p.account.id());
        assert!(app.widget::<LockView>(view).unwrap().picker_open);
        assert!(picker_shown(&app, picker));
        assert_eq!(app.resource::<KeyboardFocus>().focused(), Some(window));

        // Selecting an item, here by key, closes the sheet, restores focus,
        // and signals selection. The first arrow shows the focus, on the
        // account in use.
        app.resource_mut::<KeyboardWindow>().0 = Some(window);
        for meaning in [KeyMeaning::Down, KeyMeaning::Down, KeyMeaning::Enter] {
            key_press(&mut app, meaning);
        }
        assert!(!picker_shown(&app, picker));
        assert!(!app.widget::<LockView>(view).unwrap().picker_open);
        assert_eq!(
            app.resource::<KeyboardFocus>().focused(),
            Some(p.input.id())
        );
        assert_eq!(app.resource::<Inputs>().0, vec!["account:1"]);

        // Tap the session icon, then dismiss via ClosePicker.
        click(&mut app, p.session.id());
        assert!(picker_shown(&app, picker));
        app.emit(ClosePicker, picker.id());
        app.flush();
        app.tick();
        assert!(!app.widget::<LockView>(view).unwrap().picker_open);
        assert!(!picker_shown(&app, picker));
        assert_eq!(
            app.resource::<KeyboardFocus>().focused(),
            Some(p.input.id())
        );

        // While checking, tapping an icon does nothing.
        show_and_settle(
            &mut app,
            view,
            ViewModel {
                state: State::Checking,
                ..model
            },
        );
        click(&mut app, p.account.id());
        assert!(!app.widget::<LockView>(view).unwrap().picker_open);
    }

    #[test]
    fn power_menu_disables_the_field_and_swallows_hardware_keys() {
        let (mut app, window, view) = pin_entry(393.0, 451.0);
        show_and_settle(&mut app, view, password_model());
        let (p, menu) = {
            let lv = app.widget::<LockView>(view).unwrap();
            (lv.parts, power_menu::layer_menu(&app).unwrap().1.id())
        };
        assert_eq!(
            app.resource::<KeyboardFocus>().focused(),
            Some(p.input.id())
        );
        assert!(!app.widget::<Input>(p.input.id()).unwrap().is_disabled());

        app.signal(power_menu::ShowPowerMenu);
        app.flush();
        app.tick();
        assert!(app.widget::<LockView>(view).unwrap().power_menu_open);
        assert!(!app.widget::<LockView>(view).unwrap().typing());
        assert_eq!(app.resource::<KeyboardFocus>().focused(), Some(window));
        assert!(app.widget::<Input>(p.input.id()).unwrap().is_disabled());

        // A hardware key while the menu is up does not reach the field.
        app.emit(
            KeyPress {
                meaning: KeyMeaning::Text("x".into()),
                modifiers: Modifiers::default(),
            },
            window,
        );
        app.flush();
        app.tick();
        assert_eq!(app.widget::<Input>(p.input.id()).unwrap().text(), "");

        app.emit(power_menu::ClosePowerMenu, menu);
        app.flush();
        app.tick();
        assert!(!app.widget::<LockView>(view).unwrap().power_menu_open);
        assert!(app.widget::<LockView>(view).unwrap().typing());
        assert_eq!(
            app.resource::<KeyboardFocus>().focused(),
            Some(p.input.id())
        );
        assert!(!app.widget::<Input>(p.input.id()).unwrap().is_disabled());
    }

    /// What reached the lock, by a short name.
    #[derive(Default)]
    struct Sent(Vec<String>);
    impl Resource for Sent {}

    /// The PIN entry with a hardware keyboard.
    fn pin_entry_with_keyboard() -> (App, NodeId, NodeId) {
        let (mut app, window, view) = pin_entry(393.0, 851.0);
        app.resource_mut::<KeyboardWindow>().0 = Some(window);
        app.resource_mut::<KeyboardFocus>().focus(window);
        app.system(on_intent);
        app.init_resource::<Sent>();
        app.system(|app: &mut App, e: &UserInput| {
            let name = match e {
                UserInput::Text(t) => t.clone(),
                UserInput::Submit => "submit".into(),
                UserInput::Switch(_) => "switch".into(),
                UserInput::Expand => "expand".into(),
                UserInput::Collapse => "collapse".into(),
                _ => return,
            };
            app.resource_mut::<Sent>().0.push(name);
        });
        (app, window, view)
    }

    fn key_press(app: &mut App, meaning: KeyMeaning) {
        app.signal(KeyboardInput {
            meaning,
            state: KeyState::Pressed,
            modifiers: Modifiers::default(),
        });
        app.flush();
        app.tick();
    }

    /// Press `keys` in turn, and take what they sent.
    fn press(app: &mut App, keys: &[KeyMeaning]) -> Vec<String> {
        for meaning in keys {
            key_press(app, meaning.clone());
        }
        std::mem::take(&mut app.resource_mut::<Sent>().0)
    }

    fn digit(d: &str) -> KeyMeaning {
        KeyMeaning::Text(d.into())
    }

    #[test]
    fn enter_submits_a_typed_pin_again_after_a_wrong_one() {
        let (mut app, _, view) = pin_entry_with_keyboard();
        for _ in 0..2 {
            let sent = press(&mut app, &[digit("1"), digit("2"), KeyMeaning::Enter]);
            assert_eq!(sent, ["1", "2", "submit"]);
            let checking = ViewModel {
                state: State::Checking,
                ..pin_model()
            };
            show_and_settle(&mut app, view, checking);
            show_and_settle(&mut app, view, pin_model());
        }
    }

    #[test]
    fn enter_presses_the_numpad_key_the_arrows_moved_to() {
        let (mut app, window, view) = pin_entry_with_keyboard();
        let keys = app.widget::<LockView>(view).unwrap().parts.numpad.keys;
        let five = keys[4].1.id();
        app.signal(FocusItem(five));
        app.tick();
        app.tick();
        assert_eq!(app.resource::<NavFocus>().focused(window), Some(five));

        // The first arrow shows the ring, the second moves it, to the 6.
        let sent = press(&mut app, &[KeyMeaning::Right, KeyMeaning::Right]);
        assert_eq!(sent, [""; 0]);
        assert_eq!(press(&mut app, &[KeyMeaning::Enter]), ["6"], "no submit");
        // Typing goes back to submitting.
        let sent = press(&mut app, &[digit("1"), KeyMeaning::Enter]);
        assert_eq!(sent, ["1", "submit"]);
    }

    #[test]
    fn enter_on_the_glance_screen_only_opens_the_entry() {
        let (mut app, window, view) = pin_entry_with_keyboard();
        let glance = ViewModel {
            expanded: false,
            ..pin_model()
        };
        // The ring shows in another window, and nothing is focused here.
        let other = app.spawn(app.root(), mecha_wayland::prelude::window()).id();
        app.resource_mut::<KeyboardWindow>().0 = Some(other);
        press(&mut app, &[KeyMeaning::Down]);
        assert!(app.resource::<NavFocus>().is_visible());
        show_and_settle(&mut app, view, glance.clone());
        app.resource_mut::<KeyboardWindow>().0 = Some(window);
        assert_eq!(press(&mut app, &[KeyMeaning::Enter]), ["expand"]);

        // The ring is on a button under the glance screen.
        for button in [0, 1] {
            let p = app.widget::<LockView>(view).unwrap().parts;
            let button = [p.numpad.keys[4].1.id(), p.switch.id()][button];
            show_and_settle(&mut app, view, pin_model());
            app.signal(FocusItem(button));
            app.tick();
            app.tick();
            assert_eq!(app.resource::<NavFocus>().focused(window), Some(button));
            assert!(app.resource::<NavFocus>().is_visible());
            show_and_settle(&mut app, view, glance.clone());
            assert_eq!(press(&mut app, &[KeyMeaning::Enter]), ["expand"]);
        }
    }

    #[test]
    fn a_key_that_moves_reveals_the_entry_and_escape_goes_back() {
        let (mut app, window, view) = pin_entry_with_keyboard();
        assert_eq!(press(&mut app, &[KeyMeaning::Escape]), ["collapse"]);
        let glance = ViewModel {
            expanded: false,
            ..pin_model()
        };
        show_and_settle(&mut app, view, glance);
        assert_eq!(app.resource::<NavFocus>().focused(window), None);
        assert_eq!(press(&mut app, &[KeyMeaning::Up]), ["expand"]);
        assert_eq!(app.resource::<NavFocus>().focused(window), None);
        let unlocks = ViewModel {
            entry: Entry::Unlock,
            ..ViewModel::default()
        };
        show_and_settle(&mut app, view, unlocks);
        assert_eq!(press(&mut app, &[KeyMeaning::Tab]), ["submit"]);
    }

    /// A gamepad has intents and no keys.
    #[test]
    fn navigating_reaches_for_the_lock_without_a_key() {
        let (mut app, _, view) = pin_entry_with_keyboard();
        let send = |app: &mut App, intent: NavIntent| {
            app.signal(intent);
            app.flush();
            app.tick();
            std::mem::take(&mut app.resource_mut::<Sent>().0)
        };
        let glance = ViewModel {
            expanded: false,
            ..pin_model()
        };
        show_and_settle(&mut app, view, glance);
        for intent in [
            NavIntent::Activate,
            NavIntent::Move(NavDirection::Up),
            NavIntent::NextGroup,
        ] {
            assert_eq!(send(&mut app, intent), ["expand"], "{intent:?}");
        }
        assert_eq!(send(&mut app, NavIntent::Menu), [""; 0]);

        // In the entry they are the numpad's: from the 1, shown and pressed.
        show_and_settle(&mut app, view, pin_model());
        let one = app.widget::<LockView>(view).unwrap().parts.numpad.keys[0].1;
        app.signal(FocusItem(one.id()));
        app.tick();
        app.tick();
        assert_eq!(send(&mut app, NavIntent::Move(NavDirection::Down)), [""; 0]);
        assert_eq!(send(&mut app, NavIntent::Activate).len(), 1);

        let unlocks = ViewModel {
            entry: Entry::Unlock,
            ..ViewModel::default()
        };
        show_and_settle(&mut app, view, unlocks);
        assert_eq!(send(&mut app, NavIntent::Activate), ["submit"]);
    }

    /// The shell's keys under the lock, by gamepad: East hides them and
    /// leaves the password, South brings them back.
    #[test]
    fn a_gamepad_leaves_the_keys_and_comes_back() {
        use keyboard::{KeysIntent, are_keys_visible, keys_take_pad, show_keyboard};
        let (mut app, window, view) = pin_entry_with_keyboard();
        keyboard::spawn_ui(&mut app, 0.0);
        // As the lock's `refresh`.
        app.system(|app: &mut App, _: &keyboard::KeyboardVisibilityChanged| {
            let view = app.widgets::<LockView>().next().unwrap().0;
            let keyboard = keyboard::is_keyboard_visible(app);
            let m = ViewModel {
                keyboard,
                ..password_model()
            };
            show(app, view, m);
        });
        let settle = |app: &mut App| {
            for _ in 0..3 {
                app.flush();
                app.tick();
            }
        };
        show_and_settle(&mut app, view, password_model());
        let p = app.widget::<LockView>(view).unwrap().parts;
        let editing = |app: &App| app.resource::<KeyboardFocus>().focused();
        show_keyboard(&mut app);
        settle(&mut app);
        assert_eq!(editing(&app), Some(p.input.id()));
        assert!(keys_take_pad(&app));

        for _ in 0..2 {
            app.signal(KeysIntent::Back);
            settle(&mut app);
            assert!(!are_keys_visible(&app));
            assert_eq!(editing(&app), Some(window), "the field is left");
            assert_eq!(
                std::mem::take(&mut app.resource_mut::<Sent>().0),
                [""; 0],
                "the entry stays"
            );
            assert_eq!(
                app.resource::<NavFocus>().focused(window),
                Some(p.input.id())
            );

            // As the pad's South.
            show_keyboard(&mut app);
            app.signal(NavIntent::Activate);
            settle(&mut app);
            assert_eq!(editing(&app), Some(p.input.id()));
            assert!(keys_take_pad(&app));
        }

        app.signal(KeysIntent::Back);
        settle(&mut app);
        app.signal(NavIntent::Move(NavDirection::Right));
        settle(&mut app);
        let eye = app.resource::<NavFocus>().focused(window).unwrap();
        assert_ne!(eye, p.input.id(), "the D-pad moves in the entry");
        app.signal(NavIntent::Back);
        settle(&mut app);
        assert_eq!(app.resource::<Sent>().0, ["collapse"]);
    }

    #[test]
    fn typing_goes_back_to_the_password_from_the_eye() {
        let (mut app, window, view) = pin_entry_with_keyboard();
        show_and_settle(&mut app, view, password_model());
        let p = app.widget::<LockView>(view).unwrap().parts;
        let text = |app: &App| app.widget::<Input>(p.input.id()).unwrap().text().to_owned();
        let revealed = |app: &App| app.widget::<Field>(p.field.id()).unwrap().revealed;
        press(&mut app, &[digit("a"), KeyMeaning::Tab]);
        let eye = app.resource::<NavFocus>().focused(window).unwrap();
        assert_ne!(eye, p.input.id());

        press(&mut app, &[digit(" ")]);
        assert!(revealed(&app), "it pressed the eye");
        assert_eq!(text(&app), "a", "and typed nothing");
        press(&mut app, &[digit("b"), digit("c")]);
        assert_eq!(text(&app), "abc");
        assert_eq!(
            app.resource::<KeyboardFocus>().focused(),
            Some(p.input.id())
        );
        press(&mut app, &[KeyMeaning::Escape]);
        press(&mut app, &[KeyMeaning::Backspace]);
        assert_eq!(text(&app), "ab");
    }

    #[test]
    fn the_power_menu_keeps_the_keys_from_the_pin() {
        let (mut app, window, view) = pin_entry_with_keyboard();
        // As the lock does.
        let menu = power_menu::layer_menu(&app).unwrap().1.id();
        app.move_to(menu, slots(&app, view).3);
        app.signal(power_menu::ShowPowerMenu);
        app.flush();
        app.tick();
        app.tick();
        let sent = press(&mut app, &[KeyMeaning::Down, KeyMeaning::Down, digit("1")]);
        assert_eq!(sent, [""; 0]);
        let item = app.resource::<NavFocus>().focused(window).unwrap();
        assert!(app.ancestors(item).any(|a| a == menu));
        // Escape closes only the menu.
        assert_eq!(press(&mut app, &[KeyMeaning::Escape]), [""; 0]);
        assert!(!app.widget::<LockView>(view).unwrap().power_menu_open);
        assert_eq!(press(&mut app, &[KeyMeaning::Escape]), ["collapse"]);
    }

    #[test]
    fn switching_account_clears_and_masks_the_password() {
        let (mut app, _, view) = pin_entry(393.0, 451.0);
        let model = ViewModel {
            greeter: PickerChoices {
                accounts: vec!["mecha".into(), "guest".into()],
                account: 0,
                account_name: "mecha".into(),
                ..PickerChoices::default()
            },
            ..password_model()
        };
        show_and_settle(&mut app, view, model.clone());
        let p = app.widget::<LockView>(view).unwrap().parts;

        app.emit(
            InputEdit {
                delete_before: 0,
                delete_after: 0,
                commit: Some("hunter2".into()),
                preedit: None,
            },
            p.input.id(),
        );
        app.widget_mut::<Field>(p.field.id()).unwrap().revealed = true;
        app.flush();
        app.tick();
        assert_eq!(app.widget::<Input>(p.input.id()).unwrap().text(), "hunter2");
        assert!(app.widget::<Field>(p.field.id()).unwrap().revealed);

        show_and_settle(
            &mut app,
            view,
            ViewModel {
                greeter: PickerChoices {
                    account: 1,
                    account_name: "guest".into(),
                    ..model.greeter
                },
                ..model
            },
        );
        assert_eq!(app.widget::<Input>(p.input.id()).unwrap().text(), "");
        assert!(!app.widget::<Field>(p.field.id()).unwrap().revealed);
    }

    #[test]
    fn the_greeter_top_bar_shows_the_user_and_puts_the_session_by_the_lock() {
        let (mut app, _, view) = pin_entry(393.0, 451.0);
        let model = ViewModel {
            switch: None,
            greeter: PickerChoices {
                accounts: vec!["mecha".into(), "guest".into()],
                account: 1,
                account_name: "guest".into(),
                sessions: vec![
                    ("mechanix".into(), "Mechanix".into()),
                    ("sway".into(), "Sway".into()),
                ],
                session: 0,
            },
            ..password_model()
        };
        show_and_settle(&mut app, view, model);

        let p = app.widget::<LockView>(view).unwrap().parts;
        assert_eq!(text_of(&app, p.account_name), "guest");
        let account = rect(&app, p.account);
        let session = rect(&app, p.session);
        let padlock = rect(&app, p.padlock);
        let center_y = |r: Rect| r.y() + r.height() / 2.0;
        assert!(account.x() < session.x());
        assert!(session.right() <= padlock.x() + 0.5);
        assert!((center_y(account) - center_y(session)).abs() < 1.0);
        assert!((center_y(session) - center_y(padlock)).abs() < 1.0);

        // A single account still shows its name, without offering a picker.
        let model = ViewModel {
            switch: None,
            greeter: PickerChoices {
                account_name: "mecha".into(),
                ..PickerChoices::default()
            },
            ..password_model()
        };
        show_and_settle(&mut app, view, model);
        let p = app.widget::<LockView>(view).unwrap().parts;
        assert_eq!(text_of(&app, p.account_name), "mecha");
        assert_eq!(
            app.component::<LayoutStyle>(p.account).unwrap().display,
            Display::Flex
        );
        assert_eq!(
            app.component::<LayoutStyle>(p.session).unwrap().display,
            Display::Hidden
        );
    }

    #[test]
    fn volume_keys_show_the_osd_inside_the_lock_view() {
        let (mut app, _, view) = pin_entry(393.0, 451.0);
        let osd = app.widgets::<osd::osd::Osd>().next().unwrap().0;
        let panel = app.tree().children(osd).unwrap()[0];
        let volume = app.tree().children(panel).unwrap()[0];
        assert_eq!(
            app.component::<LayoutStyle>(osd).unwrap().display,
            Display::Hidden
        );
        assert_eq!(
            app.component::<LayoutStyle>(volume).unwrap().display,
            Display::Hidden
        );

        app.emit(osd::ShowOsd(osd::OsdKind::Volume), osd);
        app.flush();
        app.tick();
        assert_eq!(
            app.component::<LayoutStyle>(osd).unwrap().display,
            Display::Flex
        );
        assert_eq!(
            app.component::<LayoutStyle>(volume).unwrap().display,
            Display::Flex
        );

        // A touch elsewhere dismisses it.
        app.emit(
            Press {
                contact: ContactId::Touch(0),
                position: Point::default(),
                time: 0,
            },
            view,
        );
        app.flush();
        app.tick();
        assert_eq!(
            app.component::<LayoutStyle>(osd).unwrap().display,
            Display::Hidden
        );

        // Left alone, it hides itself.
        app.emit(osd::ShowOsd(osd::OsdKind::Volume), osd);
        app.flush();
        app.tick();
        assert_eq!(
            app.component::<LayoutStyle>(osd).unwrap().display,
            Display::Flex
        );
        assert!(
            app.resource::<Timers>().in_flight() > 0,
            "OSD timer not armed"
        );
        let start = Instant::now();
        while app.component::<LayoutStyle>(osd).unwrap().display != Display::Hidden
            && start.elapsed() < Duration::from_secs(3)
        {
            Ring::turn(&mut app);
        }
        app.flush();
        app.tick();
        assert_eq!(
            app.component::<LayoutStyle>(osd).unwrap().display,
            Display::Hidden
        );
    }
}
