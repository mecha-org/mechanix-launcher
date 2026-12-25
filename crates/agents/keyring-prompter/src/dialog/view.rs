//! The dialog's widget: the sheet, its header, what is asked, the fields,
//! the note and the checkbox, drawn from the [`Dialog`]'s state.

use ::prompt::sheet::{self, DISABLED_OPACITY, PasswordField, SheetOptions, TAP};
use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, SheetClosed, Text, TextContextExt, TextVariant, text,
};
use mecha_wayland::prelude::*;

use super::{Dialog, Icons, Refresh};
use crate::signals::{Answer, Kind, PromptAnswered};

const CHECKBOX: f32 = 20.0;
const CHECKBOX_RADIUS: f32 = 4.0;
const CHECKBOX_STROKE: f32 = 2.0;

pub(super) const PASSWORD: &str = "Password";
pub(super) const NEW_PASSWORD: &str = "New password";
pub(super) const CONFIRM_PASSWORD: &str = "Confirm password";
pub(super) const CONFIRM: &str = "Confirm";
pub(super) const MISMATCH: &str = "Passwords do not match";
pub(super) const CHECKING: &str = "Checking…";

/// The password field, and the second one a new password is typed again
/// in.
const FIRST: usize = 0;
const SECOND: usize = 1;

pub(super) struct KeyringDialog {
    pub(super) parts: Parts,
    pub(super) fields: [FieldState; 2],
    /// The checkbox as the user left it.
    pub(super) choice: bool,
    /// The two passwords typed didn't match: said until either changes.
    pub(super) mismatch: bool,
    /// Taking typing and answers: a prompt shows, not yet answered.
    pub(super) open: bool,
}

#[derive(Clone, Copy, Default)]
pub(super) struct FieldState {
    pub(super) empty: bool,
    /// Its length, to tell an edit from a focus change.
    pub(super) len: usize,
    /// It shows as typed (the eye), not masked.
    pub(super) revealed: bool,
    pub(super) focused: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Parts {
    pub(super) sheet: Handle<BottomSheet>,
    pub(super) cancel: Handle<Div>,
    pub(super) ok: Handle<Div>,
    pub(super) ok_icon: Handle<Icon>,
    pub(super) heading: Handle<Text>,
    pub(super) description: Handle<Text>,
    pub(super) fields: [PasswordField; 2],
    pub(super) note: Handle<Text>,
    pub(super) choice: Handle<Div>,
    pub(super) checkbox: Handle<Div>,
    pub(super) tick: Handle<Icon>,
    pub(super) choice_label: Handle<Text>,
}

pub(super) struct KeyringDialogBuilder;

impl Build for KeyringDialogBuilder {
    type Widget = KeyringDialog;
}

type Spawn<'a, 'b> = &'a mut Spawner<'b, KeyringDialog>;
type Ctx<'a, 'b> = &'a mut Context<'b, KeyringDialog>;

impl Widget for KeyringDialog {
    type Builder = KeyringDialogBuilder;

    fn build(_: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        let icons = *s.resource::<Icons>();
        let chrome = sheet::spawn(s, me, SheetOptions::full("", icons.close, icons.confirm));
        let description = s.spawn(
            chrome.body,
            text("")
                .wrap(TextWrap::Word)
                .variant(TextVariant::BodyMedium)
                .color(ColorRole::OnSurfaceVariant),
        );
        let fields = [
            sheet::password_field(s, chrome.body, PASSWORD, icons.show),
            sheet::password_field(s, chrome.body, PASSWORD, icons.show),
        ];
        let note = s.spawn(
            chrome.body,
            text("")
                .wrap(TextWrap::Word)
                .variant(TextVariant::BodySmall)
                .color(ColorRole::Error)
                .style(LayoutStyle::default().hidden()),
        );
        let (choice, checkbox, tick, choice_label) = build_choice(s, chrome.body, icons);
        let parts = Parts {
            sheet: chrome.sheet,
            cancel: chrome.cancel,
            ok: chrome.ok,
            ok_icon: chrome.ok_icon,
            heading: chrome.title,
            description,
            fields,
            note,
            choice,
            checkbox,
            tick,
            choice_label,
        };
        handle_events(s, me, &parts);
        s.on_theme(me, retheme);

        KeyringDialog {
            parts,
            fields: [FieldState {
                empty: true,
                ..FieldState::default()
            }; 2],
            choice: false,
            mismatch: false,
            open: false,
        }
    }
}

/// The checkbox's colours, which aren't roles, from the theme now: its
/// stroke, its tick and (in `sync`) its fill.
fn retheme(ctx: Ctx) {
    let (checkbox, tick) = (ctx.me().parts.checkbox, ctx.me().parts.tick);
    let stroke = ctx.color(ColorRole::OnSurfaceVariant);
    let on_primary = ctx.color(ColorRole::OnPrimary);
    if let Some(mut c) = ctx.at(checkbox) {
        c.set_border(CHECKBOX_STROKE, stroke);
    }
    if let Some(mut t) = ctx.at(tick) {
        t.set_color(on_primary);
    }
    sync(ctx);
}

/// The checkbox and its label, a row a tap anywhere on toggles.
fn build_choice(
    s: Spawn,
    body: NodeId,
    icons: Icons,
) -> (Handle<Div>, Handle<Div>, Handle<Icon>, Handle<Text>) {
    let choice = s.spawn(
        body,
        div().style(
            LayoutStyle::default()
                .row()
                .align_items(Align::Center)
                .gap(px(Spacing::Space200.dp()))
                .min_height(px(TAP))
                .hidden(),
        ),
    );
    let checkbox = s.spawn(
        choice,
        div()
            .style(
                LayoutStyle::default()
                    .size(px(CHECKBOX), px(CHECKBOX))
                    .shrink(0.0)
                    .center(),
            )
            .border(CHECKBOX_STROKE, s.color(ColorRole::OnSurfaceVariant))
            .radius(CHECKBOX_RADIUS),
    );
    let tick = s.spawn(
        checkbox,
        icon(icons.tick)
            .color(s.color(ColorRole::OnPrimary))
            .style(LayoutStyle::default().hidden()),
    );
    let label = s.spawn(
        choice,
        text("")
            .wrap(TextWrap::Word)
            .variant(TextVariant::BodyLarge)
            .color(ColorRole::OnSurface)
            .style(LayoutStyle::default().shrink(1.0).min_width(px(0.0))),
    );
    (choice, checkbox, tick, label)
}

fn handle_events(s: Spawn, me: Handle<KeyringDialog>, p: &Parts) {
    for i in [FIRST, SECOND] {
        let field = p.fields[i];
        s.on::<InputSubmit>(field.input, move |ctx, _| {
            // Return in the first of two fields moves on to the second.
            if i == FIRST && second_shown(ctx) {
                focus_field(ctx, SECOND);
            } else {
                submit(ctx);
            }
        });
        // After the input's own handlers: what it holds now.
        s.on::<InputFocus>(field.input, move |ctx, e| {
            let changed = ctx.me().fields[i].focused != e.focused;
            ctx.me().fields[i].focused = e.focused;
            if !typed(ctx, i) && changed {
                sync(ctx);
            }
        });
        s.on::<InputEdit>(field.input, move |ctx, _| {
            typed(ctx, i);
        });
        s.clickable(field.reveal, move |ctx, _| {
            ctx.me().fields[i].revealed ^= true;
            sync(ctx);
        });
    }
    s.clickable(p.ok, |ctx, _| submit(ctx));
    s.clickable(p.cancel, |ctx, _| answer(ctx, Answer::No));
    s.on::<SheetClosed>(p.sheet, |ctx, _| answer(ctx, Answer::No));
    s.clickable(p.choice, |ctx, _| {
        if ctx.me().open {
            ctx.me().choice ^= true;
            sync(ctx);
        }
    });
    s.on::<Refresh>(me, show);
}

/// What the prompt asks, if one shows and isn't answered.
fn asking(ctx: Ctx) -> Option<(Kind, bool)> {
    let dialog = ctx.resource::<Dialog>();
    let shown = dialog.shown.as_ref().filter(|s| !s.waiting)?;
    Some((shown.kind, shown.properties.password_new))
}

fn second_shown(ctx: Ctx) -> bool {
    asking(ctx) == Some((Kind::Password, true))
}

/// ✓ or Return: the password, checked against the second if it is new,
/// or yes.
fn submit(ctx: Ctx) {
    let Some((kind, new)) = asking(ctx) else {
        return;
    };
    if kind == Kind::Confirm {
        answer(ctx, Answer::Yes);
        return;
    }
    let p = ctx.me().parts;
    let Some(password) = ctx
        .widget::<Input>(p.fields[FIRST].input.id())
        .map(Input::secret)
    else {
        return;
    };
    if new {
        let Some(again) = ctx
            .widget::<Input>(p.fields[SECOND].input.id())
            .map(Input::secret)
        else {
            return;
        };
        if password.as_bytes() != again.as_bytes() {
            ctx.me().mismatch = true;
            sync(ctx);
            return;
        }
    } else if password.is_empty() {
        // An existing password is never blank: a keyring without one
        // needs no prompt.
        return;
    }
    answer(ctx, Answer::Password(password));
}

fn answer(ctx: Ctx, answer: Answer) {
    let Some(id) = ctx.resource::<Dialog>().shown.as_ref().map(|s| s.id) else {
        return;
    };
    if !ctx.me().open && !matches!(answer, Answer::No) {
        return;
    }
    for field in &mut ctx.me().fields {
        field.revealed = false;
    }
    let choice_chosen = ctx.me().choice;
    ctx.signal(PromptAnswered {
        id,
        answer,
        choice_chosen,
    });
}

/// Follow whether field `i` is empty; an edit clears the mismatch.
fn typed(ctx: Ctx, i: usize) -> bool {
    let input = ctx.me().parts.fields[i].input;
    let len = ctx
        .widget::<Input>(input.id())
        .map_or(0, |input| input.text().len());
    let empty = len == 0;
    let state = &mut ctx.me().fields[i];
    let edited = len != std::mem::replace(&mut state.len, len);
    let was_empty = std::mem::replace(&mut state.empty, empty);
    let cleared = edited && std::mem::take(&mut ctx.me().mismatch);
    if was_empty == empty && !cleared {
        return false;
    }
    sync(ctx);
    true
}

fn display(shown: bool) -> Display {
    if shown {
        Display::Flex
    } else {
        Display::Hidden
    }
}

/// The note under the fields: what is wrong, or that the password is
/// being checked.
fn note(ctx: Ctx) -> Option<(String, bool)> {
    if ctx.me().mismatch {
        return Some((MISMATCH.into(), true));
    }
    let dialog = ctx.resource::<Dialog>();
    let shown = dialog.shown.as_ref()?;
    if shown.waiting && shown.kind == Kind::Password {
        return Some((CHECKING.into(), false));
    }
    let warning = &shown.properties.warning;
    (!warning.is_empty()).then(|| (warning.clone(), true))
}

fn sync(ctx: Ctx) {
    let open = ctx.me().open;
    let kind = ctx
        .resource::<Dialog>()
        .shown
        .as_ref()
        .map(|s| (s.kind, s.properties.password_new));
    let note = note(ctx);
    let error = note.as_ref().is_some_and(|(_, error)| *error);
    let icons = *ctx.resource::<Icons>();
    let accent = ctx.color(if error {
        ColorRole::Error
    } else {
        ColorRole::Primary
    });
    let me = ctx.me();
    let (p, fields, choice) = (me.parts, me.fields, me.choice);

    for (field, state) in p.fields.iter().zip(fields) {
        let in_use = state.focused || sheet::keys_on_field(ctx, field.input, field.reveal);
        if let Some(mut i) = ctx.at(field.input) {
            i.set_hidden(!state.revealed);
            i.set_disabled(!open);
            i.set_caret_color(accent);
        }
        if let Some(mut l) = ctx.at(field.line) {
            l.set_background(accent);
        }
        if let Some(mut t) = ctx.at(field.placeholder) {
            t.set_display(display(state.empty));
        }
        if let Some(mut r) = ctx.at(field.reveal) {
            r.set_display(display(!state.empty && in_use));
            // Not while the answer is checked, or the focus would pass to it.
            r.component_mut::<NavItem>()
                .unwrap()
                .set_if_neq(NavItem(open));
        }
        if let Some(mut e) = ctx.at(field.eye) {
            e.set_sprite(if state.revealed {
                icons.hide
            } else {
                icons.show
            });
        }
    }

    let ready = match kind {
        Some((Kind::Confirm, _)) | Some((Kind::Password, true)) => true,
        Some((Kind::Password, false)) => !fields[FIRST].empty,
        None => false,
    };
    let on_surface = ctx.color(ColorRole::OnSurface);
    if let Some(mut i) = ctx.at(p.ok_icon) {
        i.set_color(if open && ready {
            on_surface
        } else {
            on_surface.with_alpha(DISABLED_OPACITY)
        });
    }

    let (line, color) = match note {
        Some((text, true)) => (text, ColorRole::Error),
        Some((text, false)) => (text, ColorRole::OnSurfaceVariant),
        None => (String::new(), ColorRole::OnSurfaceVariant),
    };
    if let Some(mut t) = ctx.at(p.note) {
        t.set_display(display(!line.is_empty()));
        t.set_text(line);
        t.set_color(color);
    }

    let primary = ctx.color(ColorRole::Primary);
    if let Some(mut b) = ctx.at(p.checkbox) {
        b.set_background(if choice { primary } else { Color::TRANSPARENT });
    }
    if let Some(mut t) = ctx.at(p.tick) {
        t.set_display(display(choice));
    }
}

/// Field `i` takes the keyboard: typing goes to it, and the on-screen
/// keyboard shows for it.
fn focus_field(ctx: Ctx, i: usize) {
    let input = ctx.me().parts.fields[i].input.id();
    ctx.emit(InputFocus { focused: true }, input);
    ctx.resource_mut::<KeyboardFocus>().focus(input);
}

/// The dialog is gone: a field gives the keyboard up, if it has it.
fn blur_fields(ctx: Ctx) {
    let inputs = ctx.me().parts.fields.map(|f| f.input.id());
    let mut focus = ctx.resource_mut::<KeyboardFocus>();
    if focus.focused().is_some_and(|f| inputs.contains(&f)) {
        focus.blur();
    }
}

pub(super) fn show(ctx: Ctx, e: &Refresh) {
    let shown = ctx
        .resource::<Dialog>()
        .shown
        .as_ref()
        .map(|s| (s.kind, s.properties.clone(), s.waiting));
    let p = ctx.me().parts;
    if e.clear {
        for field in p.fields {
            if let Some(mut i) = ctx.at(field.input) {
                // Dropped: the text is wiped.
                drop(i.take_text());
            }
        }
        for state in &mut ctx.me().fields {
            *state = FieldState {
                empty: true,
                focused: state.focused,
                ..FieldState::default()
            };
        }
        ctx.me().mismatch = false;
        ctx.me().choice = shown.as_ref().is_some_and(|s| s.1.choice_chosen);
    }
    let Some((kind, properties, waiting)) = shown else {
        ctx.me().open = false;
        sync(ctx);
        blur_fields(ctx);
        return;
    };
    // Back up, if the user dragged it away last time.
    if let Some(mut sheet) = ctx.at(p.sheet) {
        sheet.open();
    }
    let heading = [&properties.message, &properties.title]
        .into_iter()
        .find(|t| !t.is_empty())
        .cloned()
        .unwrap_or_else(|| match kind {
            Kind::Password => PASSWORD.into(),
            Kind::Confirm => CONFIRM.into(),
        });
    if let Some(mut t) = ctx.at(p.heading) {
        t.set_text(heading);
    }
    if let Some(mut t) = ctx.at(p.description) {
        t.set_display(display(!properties.description.is_empty()));
        t.set_text(properties.description.clone());
    }
    let password = kind == Kind::Password;
    let new = password && properties.password_new;
    let placeholders = [if new { NEW_PASSWORD } else { PASSWORD }, CONFIRM_PASSWORD];
    for (i, field) in p.fields.iter().enumerate() {
        let shown = if i == FIRST { password } else { new };
        if let Some(mut d) = ctx.at(field.root) {
            d.set_display(display(shown));
        }
        if let Some(mut t) = ctx.at(field.placeholder) {
            t.set_text(placeholders[i]);
        }
    }
    if let Some(mut d) = ctx.at(p.choice) {
        d.set_display(display(!properties.choice_label.is_empty()));
    }
    if let Some(mut t) = ctx.at(p.choice_label) {
        t.set_text(properties.choice_label.clone());
    }
    let open = !waiting;
    let was_open = std::mem::replace(&mut ctx.me().open, open);
    // Enabled first: a disabled field takes no focus.
    let opened = open && !was_open;
    sync(ctx);
    if opened && password {
        focus_field(ctx, FIRST);
    } else if opened {
        // On the answer that changes nothing.
        ctx.signal(FocusItem(p.cancel.id()));
    }
}
