//! The dialog's widget: the sheet, its header, the user and the field,
//! drawn from the [`Dialog`]'s state.

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, SheetClosed, Text, TextContextExt, TextOverflow,
    TextVariant, text,
};
use mecha_wayland::prelude::*;
use prompt::sheet::{self, DISABLED_OPACITY, SheetOptions};
use std::time::{Duration, Instant};

use super::{CAPS_LOCK, Clear, Countdown, Dialog, Icons, Note, Refresh};
use crate::helper::protocol::{UNSENDABLE, sendable};
use crate::signals::{AuthAnswer, AuthCancel};

const AVATAR: f32 = 40.0;

pub(super) const DEFAULT_PROMPT: &str = "Password";

pub(super) const CHECKING: &str = "Authenticating…";

pub(super) struct PolkitDialog {
    pub(super) parts: Parts,
    pub(super) empty: bool,
    pub(super) revealed: bool,
    pub(super) focused: bool,
    /// The field takes typing: a prompt is waiting. It takes the keyboard
    /// focus each time it opens.
    pub(super) open: bool,
    /// Something was typed for this request: ✓ shows from then on.
    pub(super) started: bool,
    /// The field's length, to tell an edit from a focus change.
    pub(super) len: usize,
    /// Refreshes the lockout's countdown every second.
    pub(super) tick: TimerId,
}

#[derive(Clone, Copy)]
pub(super) struct Parts {
    pub(super) sheet: Handle<BottomSheet>,
    pub(super) ok: Handle<Div>,
    pub(super) ok_icon: Handle<Icon>,
    pub(super) initial: Handle<Text>,
    pub(super) user: Handle<Text>,
    pub(super) message: Handle<Text>,
    pub(super) input: Handle<Input>,
    pub(super) placeholder: Handle<Text>,
    pub(super) reveal: Handle<Div>,
    pub(super) eye: Handle<Icon>,
    pub(super) alert: Handle<Div>,
    pub(super) line: Handle<Div>,
    pub(super) note: Handle<Text>,
}

pub(super) struct PolkitDialogBuilder;

impl Build for PolkitDialogBuilder {
    type Widget = PolkitDialog;
}

type Spawn<'a, 'b> = &'a mut Spawner<'b, PolkitDialog>;

/// The user's avatar, name, and the request's message.
struct IdentityParts {
    initial: Handle<Text>,
    user: Handle<Text>,
    message: Handle<Text>,
}

impl Widget for PolkitDialog {
    type Builder = PolkitDialogBuilder;

    fn build(_: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        let icons = *s.resource::<Icons>();
        // Tighter above and below the user, so the field clears the keys.
        let chrome = sheet::spawn(
            s,
            me,
            SheetOptions::full("Authentication required", icons.close, icons.confirm)
                .body_gap(Spacing::Space100.dp())
                .ok_hidden(true),
        );
        let who = build_identity(s, chrome.body);
        let field = sheet::password_field(s, chrome.body, DEFAULT_PROMPT, icons.show);
        let (alert, _) = sheet::end_slot(s, field.field, icons.warning, ColorRole::Error);
        let note = sheet::field_note(s, field.root, ColorRole::OnSurfaceVariant);
        let parts = Parts {
            sheet: chrome.sheet,
            ok: chrome.ok,
            ok_icon: chrome.ok_icon,
            initial: who.initial,
            user: who.user,
            message: who.message,
            input: field.input,
            placeholder: field.placeholder,
            reveal: field.reveal,
            eye: field.eye,
            alert,
            line: field.line,
            note,
        };
        let tick = handle_events(s, me, &parts, chrome.cancel);
        // The field's underline, caret and ✓ take theme colours by state.
        s.on_theme(me, sync_field);

        PolkitDialog {
            parts,
            empty: true,
            revealed: false,
            focused: false,
            open: false,
            started: false,
            len: 0,
            tick,
        }
    }
}

/// The avatar beside the user's name and the request's message.
fn build_identity(s: Spawn, body: NodeId) -> IdentityParts {
    // The avatar stays beside the name however long the message is.
    let row = s.spawn(
        body,
        div().style(
            LayoutStyle::default()
                .row()
                .align_items(Align::Start)
                .gap(px(Spacing::Space200.dp())),
        ),
    );
    let avatar = s.spawn(
        row,
        div()
            .style(
                LayoutStyle::default()
                    .size(px(AVATAR), px(AVATAR))
                    .shrink(0.0)
                    .center(),
            )
            .background(s.color(ColorRole::SecondaryFixedDim))
            .radius(AVATAR / 2.0),
    );
    s.on_theme(avatar, move |ctx| {
        let fill = ctx.color(ColorRole::SecondaryFixedDim);
        if let Some(mut a) = ctx.at(avatar) {
            a.set_background(fill);
        }
    });
    let initial = s.spawn(
        avatar,
        text("")
            .variant(TextVariant::TitleLarge)
            .color(ColorRole::Primary),
    );
    let words = s.spawn(
        row,
        div().style(
            LayoutStyle::default()
                .column()
                .grow(1.0)
                .shrink(1.0)
                .min_width(px(0.0)),
        ),
    );
    let user = s.spawn(
        words,
        text("")
            .variant(TextVariant::TitleMedium)
            .color(ColorRole::OnSurface)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis),
    );
    let message = s.spawn(
        words,
        text("")
            .wrap(TextWrap::Word)
            .variant(TextVariant::BodyMedium)
            .color(ColorRole::OnSurfaceVariant),
    );
    IdentityParts {
        initial,
        user,
        message,
    }
}

/// Wire up the parts' events; returns the lockout countdown's timer.
fn handle_events(s: Spawn, me: Handle<PolkitDialog>, p: &Parts, cancel: Handle<Div>) -> TimerId {
    s.on::<InputSubmit>(p.input, |ctx, _| submit(ctx));
    // After the input's own handlers: what it holds now.
    s.on::<InputFocus>(p.input, |ctx, e| {
        let changed = ctx.me().focused != e.focused;
        ctx.me().focused = e.focused;
        if !typed(ctx) && changed {
            sync_field(ctx);
        }
    });
    s.on::<InputEdit>(p.input, |ctx, _| {
        typed(ctx);
    });
    s.clickable(p.ok, |ctx, _| submit(ctx));
    s.clickable(p.reveal, |ctx, _| {
        ctx.me().revealed ^= true;
        sync_field(ctx);
    });
    s.clickable(cancel, |ctx, _| cancel_shown(ctx));
    s.on::<SheetClosed>(p.sheet, |ctx, _| cancel_shown(ctx));
    s.on::<Refresh>(me, show);
    let tick = s.add_interval(Duration::from_secs(1), |ctx, e| {
        let locked = ctx
            .resource::<Dialog>()
            .shown
            .as_ref()
            .and_then(|s| s.locked)
            .is_some_and(|until| until > Instant::now());
        if !locked {
            ctx.cancel_timer(e.id);
        }
        sync_field(ctx);
    });
    s.on::<Countdown>(me, |ctx, _| {
        let tick = ctx.me().tick;
        ctx.start_timer(tick);
    });
    tick
}

fn cancel_shown(ctx: &mut Context<'_, PolkitDialog>) {
    if let Some(cookie) = ctx.resource::<Dialog>().cookie() {
        ctx.signal(AuthCancel { cookie });
    }
}

/// Send the typed answer; it stays in the field, masked, while checked.
fn submit(ctx: &mut Context<'_, PolkitDialog>) {
    let cookie = ctx
        .resource::<Dialog>()
        .shown
        .as_ref()
        .filter(|s| s.prompt.is_some())
        .map(|s| s.cookie.clone());
    let Some(cookie) = cookie.filter(|_| !ctx.me().empty) else {
        return;
    };
    let input = ctx.me().parts.input;
    let Some(answer) = ctx.widget::<Input>(input.id()).map(|i| i.secret()) else {
        return;
    };
    // The helper would refuse it: say why, and leave it to edit.
    if !sendable(answer.as_bytes()) {
        if let Some(s) = ctx.resource_mut::<Dialog>().shown.as_mut() {
            s.note = Some(Note {
                text: UNSENDABLE.into(),
                error: true,
            });
        }
        sync_field(ctx);
        return;
    }
    ctx.me().revealed = false;
    ctx.signal(AuthAnswer { cookie, answer });
}

/// Follow whether the field is empty; typing after an error clears it.
fn typed(ctx: &mut Context<'_, PolkitDialog>) -> bool {
    let input = ctx.me().parts.input;
    let len = ctx
        .widget::<Input>(input.id())
        .map_or(0, |i| i.text().len());
    let empty = len == 0;
    let edited = len != std::mem::replace(&mut ctx.me().len, len);
    let cleared = edited
        && !empty
        && ctx
            .resource_mut::<Dialog>()
            .shown
            .as_mut()
            .is_some_and(|s| s.note.take_if(|n| n.error).is_some());
    if ctx.me().empty == empty && !cleared {
        return false;
    }
    ctx.me().empty = empty;
    ctx.me().started |= !empty;
    sync_field(ctx);
    true
}

/// The lockout's message, `left` to go, in whole seconds rounded up.
pub(super) fn locked_text(left: Duration) -> String {
    let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    let unit = if secs == 1 { "second" } else { "seconds" };
    format!("Too many attempts. Try again in {secs} {unit}")
}

/// The prompt as a placeholder: `Password: ` reads `Password`.
pub(super) fn placeholder(prompt: &str) -> &str {
    let p = prompt.trim().trim_end_matches(':').trim_end();
    if p.is_empty() { DEFAULT_PROMPT } else { p }
}

fn display(shown: bool) -> Display {
    if shown {
        Display::Flex
    } else {
        Display::Hidden
    }
}

fn sync_field(ctx: &mut Context<'_, PolkitDialog>) {
    let (open, secret, note, hint, checking, caps_lock) = {
        let dialog = ctx.resource::<Dialog>();
        let shown = dialog.shown.as_ref();
        let prompt = shown.and_then(|s| s.prompt.as_ref());
        let locked = shown
            .and_then(|s| s.locked)
            .map(|until| until.saturating_duration_since(Instant::now()))
            .filter(|left| !left.is_zero());
        let note = match locked {
            Some(left) => Some(Note {
                text: locked_text(left),
                error: true,
            }),
            None => shown.and_then(|s| s.note.clone()),
        };
        let last_prompt = shown.and_then(|s| s.last_prompt.as_deref());
        (
            prompt.is_some(),
            !prompt.is_some_and(|q| q.echo),
            note,
            placeholder(last_prompt.unwrap_or(DEFAULT_PROMPT)).to_owned(),
            shown.is_some_and(|s| s.checking),
            dialog.caps_lock,
        )
    };
    let (p, empty, revealed, focused, started) = {
        let me = ctx.me();
        (me.parts, me.empty, me.revealed, me.focused, me.started)
    };
    let in_use = focused || sheet::keys_on_field(ctx, p.input, p.reveal);
    let icons = *ctx.resource::<Icons>();
    let error = note.as_ref().is_some_and(|n| n.error);
    let accent = ctx.color(if error {
        ColorRole::Error
    } else {
        ColorRole::Primary
    });

    if let Some(mut i) = ctx.at(p.input) {
        i.set_hidden(secret && !revealed);
        i.set_disabled(!open);
        i.set_caret_color(accent);
    }
    // Enabled first: a disabled field takes no focus.
    if open && !std::mem::replace(&mut ctx.me().open, open) {
        focus_field(ctx);
    }
    ctx.me().open = open;
    if let Some(mut l) = ctx.at(p.line) {
        l.set_background(accent);
    }
    if let Some(mut t) = ctx.at(p.placeholder) {
        t.set_text(hint);
        t.set_display(display(empty));
    }
    if let Some(mut r) = ctx.at(p.reveal) {
        r.set_display(display(secret && !empty && in_use && !error));
        // Not while the answer is checked, or the focus would pass to it.
        r.component_mut::<NavItem>()
            .unwrap()
            .set_if_neq(NavItem(open));
    }
    if let Some(mut e) = ctx.at(p.eye) {
        e.set_sprite(if revealed { icons.hide } else { icons.show });
    }
    if let Some(mut a) = ctx.at(p.alert) {
        a.set_display(display(error));
    }
    if let Some(mut b) = ctx.at(p.ok) {
        b.set_display(display(started));
    }
    let on_surface = ctx.color(ColorRole::OnSurface);
    if let Some(mut i) = ctx.at(p.ok_icon) {
        i.set_color(if open && !empty {
            on_surface
        } else {
            on_surface.with_alpha(DISABLED_OPACITY)
        });
    }

    let quiet = ColorRole::OnSurfaceVariant;
    let (line, color) = match note {
        Some(n) if n.error => (n.text, ColorRole::Error),
        Some(n) => (n.text, quiet),
        None if checking => (CHECKING.into(), quiet),
        // Only while typing; any other note says more.
        None if open && caps_lock => (CAPS_LOCK.into(), ColorRole::Primary),
        None => (String::new(), quiet),
    };
    if let Some(mut t) = ctx.at(p.note) {
        t.set_display(display(!line.is_empty()));
        t.set_text(line);
        t.set_color(color);
    }
}

/// The field takes the keyboard: typing goes to it, and the on-screen
/// keyboard shows for it.
fn focus_field(ctx: &mut Context<'_, PolkitDialog>) {
    let input = ctx.me().parts.input.id();
    ctx.emit(InputFocus { focused: true }, input);
    ctx.resource_mut::<KeyboardFocus>().focus(input);
}

/// The dialog is gone: the field gives the keyboard up, if it has it.
fn blur_field(ctx: &mut Context<'_, PolkitDialog>) {
    let input = ctx.me().parts.input.id();
    let mut focus = ctx.resource_mut::<KeyboardFocus>();
    if focus.focused() == Some(input) {
        focus.blur();
    }
}

pub(super) fn show(ctx: &mut Context<'_, PolkitDialog>, e: &Refresh) {
    let (shown, user, message) = match &ctx.resource::<Dialog>().shown {
        Some(s) => (true, s.user.clone().unwrap_or_default(), s.message.clone()),
        None => (false, String::new(), String::new()),
    };
    let p = ctx.me().parts;
    if e.clear != Clear::Nothing {
        if let Some(mut i) = ctx.at(p.input) {
            // Dropped: the text is wiped.
            drop(i.take_text());
        }
        ctx.me().empty = true;
        ctx.me().len = 0;
        ctx.me().revealed = false;
    }
    if e.clear == Clear::All {
        ctx.me().started = false;
    }
    // Back up, if the user dragged it away last time.
    if shown && let Some(mut sheet) = ctx.at(p.sheet) {
        sheet.open();
    }
    let initial = user
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_default();
    if let Some(mut t) = ctx.at(p.initial) {
        t.set_text(initial);
    }
    if let Some(mut t) = ctx.at(p.user) {
        t.set_text(user);
    }
    if let Some(mut t) = ctx.at(p.message) {
        t.set_text(message);
    }
    sync_field(ctx);
    if !shown {
        blur_field(ctx);
    }
}
