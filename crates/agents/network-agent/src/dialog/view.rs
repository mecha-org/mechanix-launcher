//! The dialog's widget: the sheet, its header, the network and the
//! password field, drawn from the [`Dialog`]'s state.

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, SheetClosed, Text, TextContextExt, TextOverflow,
    TextVariant, text,
};
use mecha_wayland::prelude::*;
use prompt::sheet::{self, DISABLED_OPACITY, SheetOptions};

use super::password;
use super::{Dialog, Icons, Refresh};
use crate::signals::{Reply, SecretsAnswer};

const TITLE: &str = "Wi-Fi password";
const PLACEHOLDER: &str = "Password";

const AVATAR: f32 = 40.0;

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
    /// The dialog shown, to give or take the keyboard when it changes.
    pub(super) open: bool,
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
        let icons = *s.resource::<Icons>();
        let chrome = sheet::spawn(s, me, SheetOptions::full(TITLE, icons.close, icons.confirm));
        let (ssid, security) = build_network(s, chrome.body, icons);
        let field = sheet::password_field(s, chrome.body, PLACEHOLDER, icons.show);
        let (alert, _) = sheet::end_slot(s, field.field, icons.warning, ColorRole::Error);
        let note = sheet::field_note(s, field.root, ColorRole::Error);
        let parts = Parts {
            sheet: chrome.sheet,
            cancel: chrome.cancel,
            ok: chrome.ok,
            ok_icon: chrome.ok_icon,
            ssid,
            security,
            input: field.input,
            placeholder: field.placeholder,
            reveal: field.reveal,
            eye: field.eye,
            alert,
            line: field.line,
            note,
        };
        handle_events(s, me, &parts);
        // The field's underline, caret and ✓ take theme colours by state.
        s.on_theme(me, sync_field);

        PasswordDialog {
            parts,
            empty: true,
            len: 0,
            revealed: false,
            focused: false,
            open: false,
        }
    }
}

// ---- Building ----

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
    let wifi = s.spawn(avatar, icon(icons.wifi).color(s.color(ColorRole::Primary)));
    s.on_theme(avatar, move |ctx| {
        let (fill, fg) = (
            ctx.color(ColorRole::SecondaryFixedDim),
            ctx.color(ColorRole::Primary),
        );
        if let Some(mut a) = ctx.at(avatar) {
            a.set_background(fill);
        }
        if let Some(mut i) = ctx.at(wifi) {
            i.set_color(fg);
        }
    });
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

// ---- Behaviour ----

fn handle_events(s: Spawn, me: Handle<PasswordDialog>, p: &Parts) {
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
    s.clickable(p.cancel, |ctx, _| cancel(ctx));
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
fn typed(ctx: Ctx) -> bool {
    let input = ctx.me().parts.input.id();
    let len = ctx.widget::<Input>(input).map_or(0, |i| i.text().len());
    let empty = len == 0;
    let edited = len != std::mem::replace(&mut ctx.me().len, len);
    if ctx.me().empty == empty && !edited {
        return false;
    }
    ctx.me().empty = empty;
    if edited {
        ctx.resource_mut::<Dialog>().error = None;
    }
    sync_field(ctx);
    true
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
    let (p, empty, revealed, focused) = {
        let me = ctx.me();
        (me.parts, me.empty, me.revealed, me.focused)
    };
    let in_use = focused || sheet::keys_on_field(ctx, p.input, p.reveal);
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
        r.set_display(display(!empty && in_use && error.is_none()));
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
    let was_open = std::mem::replace(&mut ctx.me().open, open);
    sync_field(ctx);
    if open && !was_open {
        focus_field(ctx);
    } else if !open && was_open {
        blur_field(ctx);
    }
}
