//! The dialog's widget: the sheet, its header, the network and the
//! password field, drawn from the [`Dialog`]'s state.

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, FontContextExt, FontWeight, SheetClosed, Text,
    TextContextExt, TextOverflow, TextVariant, VerticalTrim, bottom_sheet, text,
};
use mecha_wayland::prelude::*;
use status_bar::DEFAULT_BAR_HEIGHT;

use super::password;
use super::{Dialog, HEADER_ICON, Icons, Refresh};
use crate::signals::{Reply, SecretsAnswer};

/// The backdrop over the status bar, above the sheet: Surface Container
/// Lowest, the status bar faint through it.
const BACKDROP_OPACITY: f32 = 0.85;

const TITLE: &str = "Wi-Fi password";
const PLACEHOLDER: &str = "Password";

const TAP: f32 = 48.0;
const FIELD_HEIGHT: f32 = 40.0;
const OK_CIRCLE: f32 = 32.0;
/// The header's side padding: ✕ (48), the title, ✓ (48), no gaps.
const HEADER_SIDE: f32 = 8.0;
const AVATAR: f32 = 40.0;
const STROKE: f32 = 1.0;
const DISABLED_OPACITY: f32 = 0.10;

pub(super) struct PasswordDialog {
    pub(super) parts: Parts,
    /// The field is empty.
    pub(super) empty: bool,
    /// The field's length, to tell an edit from anything else.
    pub(super) len: usize,
    /// The password shows as typed (the eye), not masked.
    pub(super) revealed: bool,
    /// The field has been given the keyboard for the request shown.
    pub(super) focused: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Parts {
    pub(super) sheet: Handle<BottomSheet>,
    pub(super) cancel: Handle<Div>,
    pub(super) ok: Handle<Div>,
    pub(super) ok_icon: Handle<Icon>,
    pub(super) ssid: Handle<Text>,
    pub(super) security: Handle<Text>,
    pub(super) input: Handle<Input>,
    pub(super) placeholder: Handle<Text>,
    pub(super) reveal: Handle<Div>,
    pub(super) eye: Handle<Icon>,
    pub(super) alert: Handle<Div>,
    pub(super) line: Handle<Div>,
    pub(super) note: Handle<Text>,
}

pub(super) struct PasswordDialogBuilder;

impl Build for PasswordDialogBuilder {
    type Widget = PasswordDialog;
}

type Spawn<'a, 'b> = &'a mut Spawner<'b, PasswordDialog>;
type Ctx<'a, 'b> = &'a mut Context<'b, PasswordDialog>;

impl Widget for PasswordDialog {
    type Builder = PasswordDialogBuilder;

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
        let (cancel, ok, ok_icon) = build_header(s, header, icons);
        let (ssid, security) = build_network(s, body, icons);
        let field = build_field(s, body, icons);
        let parts = Parts {
            sheet,
            cancel,
            ok,
            ok_icon,
            ssid,
            security,
            input: field.input,
            placeholder: field.placeholder,
            reveal: field.reveal,
            eye: field.eye,
            alert: field.alert,
            line: field.line,
            note: field.note,
        };
        handle_events(s, me, &parts);

        PasswordDialog {
            parts,
            empty: true,
            len: 0,
            revealed: false,
            focused: false,
        }
    }
}

// ---- Building ----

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

/// ✕, the title, and ✓.
fn build_header(
    s: Spawn,
    header: NodeId,
    icons: Icons,
) -> (Handle<Div>, Handle<Div>, Handle<Icon>) {
    let header_icon = Size::new(HEADER_ICON, HEADER_ICON);
    let cancel = s.spawn(header, div().style(tap_area()));
    s.spawn(
        cancel,
        icon(icons.close)
            .size(header_icon)
            .color(s.color(ColorRole::OnSurface)),
    );
    let title_large = s.typography(TextVariant::TitleLarge);
    s.spawn(
        header,
        text(TITLE)
            .variant(TextVariant::TitleLarge)
            .weight(FontWeight::Regular)
            .line_height(title_large.line_height)
            .letter_spacing(title_large.letter_spacing)
            .vertical_trim(VerticalTrim::CapHeight)
            .color(ColorRole::OnSurface)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis)
            // At the start, after ✕: the auto margin pushes ✓ to the end.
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
    (cancel, ok, ok_icon)
}

/// The Wi-Fi avatar beside the network's name and security.
fn build_network(s: Spawn, body: NodeId, icons: Icons) -> (Handle<Text>, Handle<Text>) {
    let row = s.spawn(
        body,
        div().style(
            LayoutStyle::default()
                .row()
                .align_items(Align::Center)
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
    s.spawn(avatar, icon(icons.wifi).color(s.color(ColorRole::Primary)));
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
    let ssid = s.spawn(
        words,
        text("")
            .variant(TextVariant::TitleMedium)
            .color(ColorRole::OnSurface)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis),
    );
    let security = s.spawn(
        words,
        text("")
            .variant(TextVariant::BodySmall)
            .color(ColorRole::OnSurfaceVariant)
            .max_lines(1),
    );
    (ssid, security)
}

/// The password field's parts.
struct FieldParts {
    input: Handle<Input>,
    placeholder: Handle<Text>,
    reveal: Handle<Div>,
    eye: Handle<Icon>,
    alert: Handle<Div>,
    line: Handle<Div>,
    note: Handle<Text>,
}

/// The input with its placeholder, the eye and alert icons at its end,
/// the underline, and the note below.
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
    let end_room = px(TAP);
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
            // Kept out of the on-screen keyboard's learning and suggestions.
            .content_hint(ContentHint::HIDDENTEXT | ContentHint::SENSITIVEDATA)
            .content_purpose(ContentPurpose::Password)
            .style(
                LayoutStyle::default()
                    .row()
                    .align_items(Align::Center)
                    .width(percent(100.0))
                    .min_height(px(FIELD_HEIGHT))
                    .padding(Insets::new(px(0.0), end_room, px(0.0), inset)),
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
                .inset(Insets::new(px(0.0), end_room, px(0.0), inset))
                .row()
                .align_items(Align::Center),
        ),
    );
    let placeholder = s.spawn(
        hint_box,
        text(PLACEHOLDER)
            .variant(TextVariant::BodyLarge)
            .color(ColorRole::OnSurfaceVariant)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis),
    );
    // At the field's end, beside the input, so a press on it keeps the
    // field's focus. The eye and the alert share the spot.
    let end_slot = || {
        div().style(
            LayoutStyle::default()
                .absolute()
                .inset(Insets::new(px(0.0), px(0.0), px(0.0), auto()))
                .width(end_room)
                .center()
                .hidden(),
        )
    };
    let reveal = s.spawn(field, end_slot());
    let eye = s.spawn(
        reveal,
        icon(icons.show).color(s.color(ColorRole::OnSurface)),
    );
    let alert = s.spawn(field, end_slot());
    s.spawn(alert, icon(icons.warning).color(s.color(ColorRole::Error)));
    let line = s.spawn(
        root,
        div()
            .style(LayoutStyle::default().size(percent(100.0), px(STROKE)))
            .background(s.color(ColorRole::Primary)),
    );
    let note = s.spawn(
        root,
        text("")
            .variant(TextVariant::BodySmall)
            .color(ColorRole::Error)
            .style(LayoutStyle::default().padding(Insets::new(
                px(Spacing::Space100.dp()),
                inset,
                px(0.0),
                inset,
            ))),
    );
    FieldParts {
        input,
        placeholder,
        reveal,
        eye,
        alert,
        line,
        note,
    }
}

// ---- Behaviour ----

fn handle_events(s: Spawn, me: Handle<PasswordDialog>, p: &Parts) {
    s.on::<InputSubmit>(p.input, |ctx, _| submit(ctx));
    // After the input's own handlers: what it holds now.
    s.on::<InputEdit>(p.input, |ctx, _| typed(ctx));
    s.on::<Clicked>(p.ok, |ctx, _| submit(ctx));
    s.on::<Clicked>(p.reveal, |ctx, _| {
        ctx.me().revealed ^= true;
        sync_field(ctx);
    });
    s.on::<Clicked>(p.cancel, |ctx, _| cancel(ctx));
    s.on::<SheetClosed>(p.sheet, |ctx, _| cancel(ctx));
    s.on::<Refresh>(me, show);
}

/// ✓ or Return: send the password, or say why it can't be sent.
fn submit(ctx: Ctx) {
    let Some((id, kind)) = ctx
        .resource::<Dialog>()
        .shown
        .as_ref()
        .map(|s| (s.id, s.request.kind))
    else {
        return;
    };
    if ctx.me().empty {
        return;
    }
    let input = ctx.me().parts.input.id();
    let Some(checked) = ctx
        .widget::<Input>(input)
        .map(|i| password::check(kind, i.text()))
    else {
        return;
    };
    if let Err(why) = checked {
        ctx.resource_mut::<Dialog>().error = Some(why);
        sync_field(ctx);
        return;
    }
    let Some(secret) = ctx.widget::<Input>(input).map(|i| i.secret()) else {
        return;
    };
    ctx.signal(SecretsAnswer {
        id,
        reply: Reply::Password(secret),
    });
}

/// ✕ or a drag down.
fn cancel(ctx: Ctx) {
    let id = ctx.resource::<Dialog>().shown.as_ref().map(|s| s.id);
    if let Some(id) = id {
        ctx.signal(SecretsAnswer {
            id,
            reply: Reply::Cancel,
        });
    }
}

/// Follow whether the field is empty; typing after an error clears it.
fn typed(ctx: Ctx) {
    let input = ctx.me().parts.input.id();
    let len = ctx.widget::<Input>(input).map_or(0, |i| i.text().len());
    let edited = len != std::mem::replace(&mut ctx.me().len, len);
    ctx.me().empty = len == 0;
    if edited {
        ctx.resource_mut::<Dialog>().error = None;
    }
    sync_field(ctx);
}

fn display(shown: bool) -> Display {
    if shown {
        Display::Flex
    } else {
        Display::Hidden
    }
}

/// The field: masked or not, its error, the eye, and whether ✓ is dimmed.
/// All that typing changes.
fn sync_field(ctx: Ctx) {
    let (open, error) = {
        let dialog = ctx.resource::<Dialog>();
        (dialog.shown.is_some(), dialog.error)
    };
    let (p, empty, revealed) = {
        let me = ctx.me();
        (me.parts, me.empty, me.revealed)
    };
    let icons = *ctx.resource::<Icons>();
    let accent = ctx.color(if error.is_some() {
        ColorRole::Error
    } else {
        ColorRole::Primary
    });
    if let Some(mut i) = ctx.at(p.input) {
        i.set_hidden(!revealed);
        i.set_disabled(!open);
        i.set_caret_color(accent);
    }
    if let Some(mut t) = ctx.at(p.placeholder) {
        t.set_display(display(empty));
    }
    if let Some(mut l) = ctx.at(p.line) {
        l.set_background(accent);
    }
    if let Some(mut r) = ctx.at(p.reveal) {
        r.set_display(display(!empty && error.is_none()));
    }
    if let Some(mut e) = ctx.at(p.eye) {
        e.set_sprite(if revealed { icons.hide } else { icons.show });
    }
    if let Some(mut a) = ctx.at(p.alert) {
        a.set_display(display(error.is_some()));
    }
    if let Some(mut t) = ctx.at(p.note) {
        t.set_display(display(error.is_some()));
        t.set_text(error.unwrap_or_default());
    }
    let on_surface = ctx.color(ColorRole::OnSurface);
    if let Some(mut i) = ctx.at(p.ok_icon) {
        i.set_color(if open && !empty {
            on_surface
        } else {
            on_surface.with_alpha(DISABLED_OPACITY)
        });
    }
    // Enabled above first: a disabled field takes no focus.
    if std::mem::replace(&mut ctx.me().focused, open) != open {
        if open {
            focus_field(ctx);
        } else {
            blur_field(ctx);
        }
    }
}

/// The field takes the keyboard: typing goes to it, and the on-screen
/// keyboard shows for it. No tap needed.
fn focus_field(ctx: Ctx) {
    let input = ctx.me().parts.input.id();
    ctx.emit(InputFocus { focused: true }, input);
    ctx.resource_mut::<KeyboardFocus>().focus(input);
}

/// The dialog is gone: the field gives the keyboard up, if it has it.
fn blur_field(ctx: Ctx) {
    let input = ctx.me().parts.input.id();
    let mut focus = ctx.resource_mut::<KeyboardFocus>();
    if focus.focused() == Some(input) {
        focus.blur();
    }
}

/// A new request, or none: empty the field, and draw it all.
fn show(ctx: Ctx, _: &Refresh) {
    let (ssid, security) = match &ctx.resource::<Dialog>().shown {
        Some(s) => (s.request.ssid.clone(), password::security(s.request.kind)),
        None => (String::new(), ""),
    };
    let p = ctx.me().parts;
    if let Some(mut i) = ctx.at(p.input) {
        // Dropped: the text is wiped.
        drop(i.take_text());
    }
    ctx.me().empty = true;
    ctx.me().len = 0;
    ctx.me().revealed = false;
    let open = ctx.resource::<Dialog>().shown.is_some();
    // Back up, if the user dragged it away last time.
    if open && let Some(mut sheet) = ctx.at(p.sheet) {
        sheet.open();
    }
    if let Some(mut t) = ctx.at(p.ssid) {
        t.set_text(ssid);
    }
    if let Some(mut t) = ctx.at(p.security) {
        t.set_text(security);
    }
    sync_field(ctx);
}
