//! The dialog's widget: the sheet with ✕, the title and ✓; the device
//! sending (its icon, name and address, as the pairing dialog shows
//! one); below it the file's name and size; then the message. Drawn from
//! the [`Dialog`](super::Dialog)'s state on [`Refresh`].

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, FontWeight, SheetClosed, Text, TextContextExt,
    TextOverflow, TextVariant, VerticalTrim, bottom_sheet, text,
};
use mecha_wayland::prelude::*;

use super::prompt::{MESSAGE, TITLE, UNKNOWN_DEVICE, format_size};
use super::{Dialog, HEADER_ICON, Icons, Refresh};
use crate::signals::{PushAnswer, Reply};

/// The backdrop over the screen around the sheet: Surface Container
/// Lowest, the status bar faint through it.
const BACKDROP_OPACITY: f32 = 0.85;
const TAP: f32 = 48.0;
const OK_CIRCLE: f32 = 32.0;
/// The header's side padding: ✕ (48), the title, ✓ (48), no gaps.
const HEADER_SIDE: f32 = 8.0;
const AVATAR: f32 = 32.0;
const FILE_RADIUS: f32 = 12.0;

pub(super) struct ReceiveDialog {
    pub(super) parts: Parts,
    /// The avatar's sprite: the device's kind.
    pub(super) avatar: SpriteId,
}

#[derive(Clone, Copy)]
pub(super) struct Parts {
    pub(super) sheet: Handle<BottomSheet>,
    pub(super) cancel: Handle<Div>,
    pub(super) ok: Handle<Div>,
    pub(super) avatar: Handle<Icon>,
    /// The device's name.
    pub(super) device: Handle<Text>,
    /// The device's address, under its name once it has one.
    pub(super) address: Handle<Text>,
    /// The file's name.
    pub(super) name: Handle<Text>,
    pub(super) size: Handle<Text>,
}

pub(super) struct ReceiveDialogBuilder;

impl Build for ReceiveDialogBuilder {
    type Widget = ReceiveDialog;
}

type Spawn<'a, 'b> = &'a mut Spawner<'b, ReceiveDialog>;
type Ctx<'a, 'b> = &'a mut Context<'b, ReceiveDialog>;

impl Widget for ReceiveDialog {
    type Builder = ReceiveDialogBuilder;

    fn build(_: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .absolute()
            .inset(Insets::all(px(0.0)))
            .size(percent(100.0), percent(100.0));
        let backdrop = s
            .color(ColorRole::SurfaceContainerLowest)
            .with_alpha(BACKDROP_OPACITY);
        *s.component_mut::<Paint>(me).unwrap() = Paint::Quad(Quad::new(backdrop));
        let icons = *s.resource::<Icons>();

        let sheet = s.spawn(me, bottom_sheet());
        let (header, body) = style_sheet(s, sheet);
        let (cancel, ok) = build_header(s, header, icons);
        let (avatar, device, address) = build_device(s, body, icons);
        let (name, size) = build_file(s, body);
        s.spawn(
            body,
            text(MESSAGE)
                .wrap(TextWrap::Word)
                .variant(TextVariant::BodyMedium)
                .color(ColorRole::OnSurfaceVariant),
        );
        let parts = Parts {
            sheet,
            cancel,
            ok,
            avatar,
            device,
            address,
            name,
            size,
        };
        s.on::<Clicked>(parts.ok, |ctx, _| answer(ctx, Reply::Accept));
        s.on::<Clicked>(parts.cancel, |ctx, _| answer(ctx, Reply::Reject));
        s.on::<SheetClosed>(parts.sheet, |ctx, _| answer(ctx, Reply::Reject));
        s.on::<Refresh>(me, show);
        ReceiveDialog {
            parts,
            avatar: icons.bluetooth,
        }
    }
}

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
            .row_gap(px(Spacing::Space150.dp()))
            .padding(Insets::new(
                px(Spacing::Space100.dp()),
                px(Spacing::Space200.dp()),
                px(Spacing::Space300.dp()),
                px(Spacing::Space200.dp()),
            ))
    });
    (header.into(), body.into())
}

/// ✕, the title, and ✓.
fn build_header(s: Spawn, header: NodeId, icons: Icons) -> (Handle<Div>, Handle<Div>) {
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
    s.spawn(
        ok_circle,
        icon(icons.confirm)
            .size(header_icon)
            .color(s.color(ColorRole::OnSurface)),
    );
    (cancel, ok)
}


/// The device's avatar beside its name and address, as the pairing
/// dialog shows one.
fn build_device(s: Spawn, body: NodeId, icons: Icons) -> (Handle<Icon>, Handle<Text>, Handle<Text>) {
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
            .background(s.color(ColorRole::SurfaceContainerHighest))
            .radius(AVATAR / 2.0),
    );
    let avatar = s.spawn(
        avatar,
        icon(icons.bluetooth).color(s.color(ColorRole::Primary)),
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
    let name = s.spawn(
        words,
        text("")
            .variant(TextVariant::TitleLarge)
            .color(ColorRole::OnSurface)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis),
    );
    let address = s.spawn(
        words,
        text("")
            .variant(TextVariant::BodyMedium)
            .color(ColorRole::OnSurfaceVariant)
            .max_lines(1),
    );
    (avatar, name, address)
}

/// The file's name and size, in a box under the device.
fn build_file(s: Spawn, body: NodeId) -> (Handle<Text>, Handle<Text>) {
    let inset = px(Spacing::Space200.dp());
    let file = s.spawn(
        body,
        div()
            .style(
                LayoutStyle::default()
                    .column()
                    .width(percent(100.0))
                    .gap(px(Spacing::Space50.dp()))
                    .padding(Insets::new(
                        px(Spacing::Space150.dp()),
                        inset,
                        px(Spacing::Space150.dp()),
                        inset,
                    ))
                    // With the body's gap, 24 dp above the message.
                    .margin(Insets::new(
                        px(0.0),
                        px(0.0),
                        px(Spacing::Space150.dp()),
                        px(0.0),
                    )),
            )
            .background(s.color(ColorRole::SurfaceContainerHighest))
            .radius(FILE_RADIUS),
    );
    let name = s.spawn(
        file,
        text("")
            .variant(TextVariant::BodyLarge)
            .color(ColorRole::OnSurface)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis),
    );
    let size = s.spawn(
        file,
        text("")
            .variant(TextVariant::BodyMedium)
            .color(ColorRole::OnSurfaceVariant)
            .max_lines(1),
    );
    (name, size)
}

/// ✓, ✕ or a drag down: answer the push shown.
fn answer(ctx: Ctx, reply: Reply) {
    let Some(id) = ctx.resource::<Dialog>().shown.as_ref().map(|r| r.id) else {
        return;
    };
    ctx.signal(PushAnswer { id, reply });
}

fn display(shown: bool) -> Display {
    if shown {
        Display::Flex
    } else {
        Display::Hidden
    }
}

/// Redraw the push shown, and open the sheet again if it was dragged away.
fn show(ctx: Ctx, _: &Refresh) {
    let (open, device, address, sprite, name, size) = {
        let dialog = ctx.resource::<Dialog>();
        let icons = ctx.resource::<Icons>();
        match &dialog.shown {
            Some(r) => {
                let (device, address, sprite) = match &r.device {
                    Some(d) => (
                        d.name.clone(),
                        d.address.clone(),
                        icons.device(d.icon.as_deref()),
                    ),
                    None => (UNKNOWN_DEVICE.to_owned(), String::new(), icons.bluetooth),
                };
                (
                    true,
                    device,
                    address,
                    sprite,
                    r.file.name.clone(),
                    r.file.size.map(format_size),
                )
            }
            None => (
                false,
                String::new(),
                String::new(),
                icons.bluetooth,
                String::new(),
                None,
            ),
        }
    };
    let p = ctx.me().parts;
    if ctx.me().avatar != sprite {
        ctx.me().avatar = sprite;
        if let Some(mut i) = ctx.at(p.avatar) {
            i.set_sprite(sprite);
        }
    }
    // The address is the name until the device's is read.
    let named = !address.is_empty() && device != address;
    if let Some(mut t) = ctx.at(p.device) {
        t.set_text(device);
    }
    if let Some(mut t) = ctx.at(p.address) {
        t.set_display(display(named));
        t.set_text(address);
    }
    if let Some(mut t) = ctx.at(p.name) {
        t.set_text(name);
    }
    if let Some(mut t) = ctx.at(p.size) {
        t.set_display(display(size.is_some()));
        t.set_text(size.unwrap_or_default());
    }
    if open && let Some(mut sheet) = ctx.at(p.sheet) {
        sheet.open();
    }
}
