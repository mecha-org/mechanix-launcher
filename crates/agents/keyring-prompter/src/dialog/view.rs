//! The dialog's widget: the sheet, its header, what is asked, the fields,
//! the note and the checkbox, drawn from the [`Dialog`]'s state.

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, FontContextExt, FontWeight, SheetClosed, Text,
    TextContextExt, TextOverflow, TextVariant, VerticalTrim, bottom_sheet, text,
};
use mecha_wayland::prelude::*;
use status_bar::DEFAULT_BAR_HEIGHT;

use super::{Dialog, HEADER_ICON, Icons, Refresh};
use crate::signals::{Answer, Kind, PromptAnswered};

/// The backdrop over the status bar, above the sheet: Surface Container
/// Lowest, the status bar faint through it.
const BACKDROP_OPACITY: f32 = 0.85;

const TAP: f32 = 48.0;
const FIELD_HEIGHT: f32 = 40.0;
const OK_CIRCLE: f32 = 32.0;
/// The header's side padding: ✕ (48), the title, ✓ (48), no gaps.
const HEADER_SIDE: f32 = 8.0;
const DISABLED_OPACITY: f32 = 0.10;
const STROKE: f32 = 1.0;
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
    pub(super) fields: [FieldParts; 2],
    pub(super) note: Handle<Text>,
    pub(super) choice: Handle<Div>,
    pub(super) checkbox: Handle<Div>,
    pub(super) tick: Handle<Icon>,
    pub(super) choice_label: Handle<Text>,
}

#[derive(Clone, Copy)]
pub(super) struct FieldParts {
    pub(super) root: Handle<Div>,
    pub(super) input: Handle<Input>,
    pub(super) placeholder: Handle<Text>,
    pub(super) reveal: Handle<Div>,
    pub(super) eye: Handle<Icon>,
    pub(super) line: Handle<Div>,
}

pub(super) struct KeyringDialogBuilder;

impl Build for KeyringDialogBuilder {
    type Widget = KeyringDialog;
}

type Spawn<'a, 'b> = &'a mut Spawner<'b, KeyringDialog>;
type Ctx<'a, 'b> = &'a mut Context<'b, KeyringDialog>;

fn tap_area() -> LayoutStyle {
    LayoutStyle::default()
        .size(px(TAP), px(TAP))
        .shrink(0.0)
        .center()
}

/// Replace `node`'s layout with `change` of it.
fn restyle(s: Spawn, node: impl Into<NodeId>, change: impl FnOnce(LayoutStyle) -> LayoutStyle) {
    let mut style = s.component_mut::<LayoutStyle>(node).unwrap();
    let changed = change(style.clone());
    *style = changed;
}

impl Widget for KeyringDialog {
    type Builder = KeyringDialogBuilder;

    fn build(_: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .absolute()
            .inset(Insets::all(px(0.0)))
            .size(percent(100.0), percent(100.0))
            // The sheet fills all but the status bar, which dims behind
            // the backdrop.
            .padding(Insets::new(
                px(DEFAULT_BAR_HEIGHT),
                px(0.0),
                px(0.0),
                px(0.0),
            ));
        let backdrop = s
            .color(ColorRole::SurfaceContainerLowest)
            .with_alpha(BACKDROP_OPACITY);
        *s.component_mut::<Paint>(me).unwrap() = Paint::Quad(Quad::new(backdrop));
        let icons = *s.resource::<Icons>();

        let sheet = s.spawn(me, bottom_sheet().height(percent(100.0)));
        let (header, body) = style_sheet(s, sheet);
        let (cancel, heading, ok, ok_icon) = build_header(s, header, icons);
        let description = s.spawn(
            body,
            text("")
                .wrap(TextWrap::Word)
                .variant(TextVariant::BodyMedium)
                .color(ColorRole::OnSurfaceVariant),
        );
        let fields = [build_field(s, body, icons), build_field(s, body, icons)];
        let note = s.spawn(
            body,
            text("")
                .wrap(TextWrap::Word)
                .variant(TextVariant::BodySmall)
                .color(ColorRole::Error)
                .style(LayoutStyle::default().hidden()),
        );
        let (choice, checkbox, tick, choice_label) = build_choice(s, body, icons);
        let parts = Parts {
            sheet,
            cancel,
            ok,
            ok_icon,
            heading,
            description,
            fields,
            note,
            choice,
            checkbox,
            tick,
            choice_label,
        };
        handle_events(s, me, &parts);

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

/// Fit the sheet's header and body to the dialog; returns them.
fn style_sheet(s: Spawn, sheet: Handle<BottomSheet>) -> (NodeId, NodeId) {
    let (header, body, title) = {
        let w = s.widget::<BottomSheet>(sheet).expect("the sheet is built");
        (w.header(), w.body(), w.title())
    };
    // Our title replaces the sheet's, which would sit before the ✕.
    restyle(s, title, LayoutStyle::hidden);
    restyle(s, header, |style| {
        style
            .justify(Justify::Start)
            .column_gap(px(0.0))
            .padding(Insets::new(
                px(Spacing::Space100.dp()),
                px(HEADER_SIDE),
                px(Spacing::Space100.dp()),
                px(HEADER_SIDE),
            ))
    });
    restyle(s, body, |style| {
        style
            .row_gap(px(Spacing::Space200.dp()))
            .padding(Insets::new(
                px(0.0),
                px(Spacing::Space300.dp()),
                px(Spacing::Space300.dp()),
                px(Spacing::Space300.dp()),
            ))
    });
    (header.into(), body.into())
}

/// ✕, the heading, and ✓.
fn build_header(
    s: Spawn,
    header: NodeId,
    icons: Icons,
) -> (Handle<Div>, Handle<Text>, Handle<Div>, Handle<Icon>) {
    let header_icon = Size::new(HEADER_ICON, HEADER_ICON);
    let cancel = s.spawn(header, div().style(tap_area()));
    s.spawn(
        cancel,
        icon(icons.close)
            .size(header_icon)
            .color(s.color(ColorRole::OnSurface)),
    );
    let title_large = s.typography(TextVariant::TitleLarge);
    let heading = s.spawn(
        header,
        text("")
            .variant(TextVariant::TitleLarge)
            .weight(FontWeight::Regular)
            .line_height(title_large.line_height)
            .letter_spacing(title_large.letter_spacing)
            .vertical_trim(VerticalTrim::CapHeight)
            .color(ColorRole::OnSurface)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis)
            // After ✕: the auto margin pushes ✓ to the end.
            .style(LayoutStyle::default().margin(Insets::new(px(0.0), auto(), px(0.0), px(0.0)))),
    );
    let ok = s.spawn(header, div().style(tap_area()));
    let ok_circle = s.spawn(
        ok,
        div()
            .style(
                LayoutStyle::default()
                    .size(px(OK_CIRCLE), px(OK_CIRCLE))
                    .center(),
            )
            .background(s.color(ColorRole::SurfaceContainerHighest))
            .radius(OK_CIRCLE / 2.0),
    );
    let ok_icon = s.spawn(
        ok_circle,
        icon(icons.confirm)
            .size(header_icon)
            .color(s.color(ColorRole::OnSurface).with_alpha(DISABLED_OPACITY)),
    );
    (cancel, heading, ok, ok_icon)
}

/// A masked field with its placeholder, the eye at its end, and the
/// underline.
fn build_field(s: Spawn, body: NodeId, icons: Icons) -> FieldParts {
    let root = s.spawn(
        body,
        div().style(LayoutStyle::default().column().width(percent(100.0))),
    );
    let field = s.spawn(
        root,
        div().style(LayoutStyle::default().relative().width(percent(100.0))),
    );
    let inset = px(Spacing::Space200.dp());
    let eye_room = px(TAP);
    let font = s.font(FontWeight::Regular);
    // As the placeholder over it.
    let text_size = s.typography(TextVariant::BodyLarge).font_size.round() as u16;
    let input = s.spawn(
        field,
        input(font)
            .size(text_size)
            .color(s.color(ColorRole::OnSurface))
            .caret(s.color(ColorRole::Primary))
            .background(Color::TRANSPARENT)
            .border(0.0, Color::TRANSPARENT)
            .content_hint(ContentHint::HIDDENTEXT | ContentHint::SENSITIVEDATA)
            .content_purpose(ContentPurpose::Password)
            .style(
                LayoutStyle::default()
                    .row()
                    .align_items(Align::Center)
                    .width(percent(100.0))
                    .min_height(px(FIELD_HEIGHT))
                    .padding(Insets::new(px(0.0), eye_room, px(0.0), inset)),
            ),
    );
    *s.component_mut::<LayoutStyle>(input).unwrap() =
        LayoutStyle::default().relative().width(percent(100.0));
    // Inside the input, so a press on it focuses the field.
    let hint_box = s.spawn(
        input,
        div().style(
            LayoutStyle::default()
                .absolute()
                .inset(Insets::new(px(0.0), eye_room, px(0.0), inset))
                .row()
                .align_items(Align::Center),
        ),
    );
    let placeholder = s.spawn(
        hint_box,
        text(PASSWORD)
            .variant(TextVariant::BodyLarge)
            .color(ColorRole::OnSurfaceVariant)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis),
    );
    // At the field's end, beside the input, so a press on it keeps the
    // field's focus.
    let reveal = s.spawn(
        field,
        div().style(
            LayoutStyle::default()
                .absolute()
                .inset(Insets::new(px(0.0), px(0.0), px(0.0), auto()))
                .width(eye_room)
                .center()
                .hidden(),
        ),
    );
    let eye = s.spawn(
        reveal,
        icon(icons.show).color(s.color(ColorRole::OnSurface)),
    );
    let line = s.spawn(
        root,
        div()
            .style(LayoutStyle::default().size(percent(100.0), px(STROKE)))
            .background(s.color(ColorRole::Primary)),
    );
    FieldParts {
        root,
        input,
        placeholder,
        reveal,
        eye,
        line,
    }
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
        s.on::<Clicked>(field.reveal, move |ctx, _| {
            ctx.me().fields[i].revealed ^= true;
            sync(ctx);
        });
    }
    s.on::<Clicked>(p.ok, |ctx, _| submit(ctx));
    s.on::<Clicked>(p.cancel, |ctx, _| answer(ctx, Answer::No));
    s.on::<SheetClosed>(p.sheet, |ctx, _| answer(ctx, Answer::No));
    s.on::<Clicked>(p.choice, |ctx, _| {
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
            r.set_display(display(!state.empty && state.focused));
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
    }
}
