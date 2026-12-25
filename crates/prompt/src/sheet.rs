//! Shared bottom-sheet chrome and masked password field for shell prompts:
//! ✕, a `TitleLarge` heading, ✓ in a circular badge, a styled body, and a
//! masked `Input` with a placeholder, trailing eye reveal slot and underline.
//!
//! Without a pointer, the sheet keeps the focus and Back does what ✕ does
//! (see [`navigable`]). Its owner makes ✕ and ✓ `clickable`.

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetBuilder, FontContextExt, FontWeight, Text, TextOverflow, TextVariant,
    VerticalTrim, bottom_sheet, text,
};
use mecha_wayland::prelude::*;

/// The header's icons (✕, ✓), in pixels.
pub const HEADER_ICON: u32 = 20;
/// Touch target width/height for header buttons and trailing field icons.
pub const TAP: f32 = 48.0;
/// The header's side padding: ✕ (48), the title, ✓ (48), no gaps.
pub const HEADER_SIDE: f32 = 8.0;
/// Opacity for a disabled ✓ icon.
pub const DISABLED_OPACITY: f32 = 0.10;

const OK_CIRCLE: f32 = 32.0;
const FIELD_HEIGHT: f32 = 40.0;
const STROKE: f32 = 1.0;

/// Options for spawning a prompt's bottom sheet and header.
pub struct SheetOptions<'a> {
    pub title: &'a str,
    /// ✕ and ✓ icons, [`HEADER_ICON`] pixels high.
    pub close: SpriteId,
    pub confirm: SpriteId,
    /// Fill the prompt window height (`percent(100.0)`), or wrap content.
    pub full_height: bool,
    /// Start with the ✓ icon at full opacity (`true`) or dimmed (`false`).
    pub ok_enabled: bool,
    /// Start with the ✓ button hidden (e.g. until the user types).
    pub ok_hidden: bool,
    /// Vertical gap between children in the sheet body.
    pub body_gap: f32,
    /// Padding of the sheet body.
    pub body_padding: Insets<f32>,
}

/// The body's padding unless a prompt says otherwise: none above, 24 dp
/// around the rest.
fn body_padding() -> Insets<f32> {
    let side = Spacing::Space300.dp();
    Insets::new(0.0, side, side, side)
}

impl<'a> SheetOptions<'a> {
    /// A full-height dialog sheet with standard body padding and dimmed ✓.
    pub fn full(title: &'a str, close: SpriteId, confirm: SpriteId) -> Self {
        Self {
            title,
            close,
            confirm,
            full_height: true,
            ok_enabled: false,
            ok_hidden: false,
            body_gap: Spacing::Space200.dp(),
            body_padding: body_padding(),
        }
    }

    /// A compact content-sized sheet with enabled ✓ (e.g. yes/no question).
    pub fn compact(title: &'a str, close: SpriteId, confirm: SpriteId) -> Self {
        Self {
            title,
            close,
            confirm,
            full_height: false,
            ok_enabled: true,
            ok_hidden: false,
            body_gap: 0.0,
            body_padding: body_padding(),
        }
    }

    pub fn body_gap(mut self, gap: f32) -> Self {
        self.body_gap = gap;
        self
    }

    pub fn body_left(mut self, left: f32) -> Self {
        self.body_padding.left = left;
        self
    }

    pub fn body_padding(mut self, padding: Insets<f32>) -> Self {
        self.body_padding = padding;
        self
    }

    pub fn ok_hidden(mut self, hidden: bool) -> Self {
        self.ok_hidden = hidden;
        self
    }
}

/// Handles to the prompt sheet's chrome.
#[derive(Clone, Copy)]
pub struct SheetChrome {
    pub sheet: Handle<BottomSheet>,
    pub body: NodeId,
    pub cancel: Handle<Div>,
    pub title: Handle<Text>,
    pub ok: Handle<Div>,
    pub ok_icon: Handle<Icon>,
}

/// Handles to a masked password field with placeholder, reveal eye and
/// underline.
#[derive(Clone, Copy)]
pub struct PasswordField {
    pub root: Handle<Div>,
    /// The input wrapper where trailing end-slot icons attach.
    pub field: Handle<Div>,
    pub input: Handle<Input>,
    pub placeholder: Handle<Text>,
    pub reveal: Handle<Div>,
    pub eye: Handle<Icon>,
    pub line: Handle<Div>,
}

fn tap_area() -> LayoutStyle {
    LayoutStyle::default()
        .size(px(TAP), px(TAP))
        .shrink(0.0)
        .center()
}

pub(crate) fn restyle<W: Widget>(
    s: &mut Spawner<'_, W>,
    node: impl Into<NodeId>,
    change: impl FnOnce(LayoutStyle) -> LayoutStyle,
) {
    let mut style = s.component_mut::<LayoutStyle>(node).unwrap();
    let changed = change(style.clone());
    *style = changed;
}

/// Make `me`, the whole of a prompt, a modal column, and its header a row
/// entered at its end: ✓, or ✕ while ✓ is hidden. So a field that goes
/// disabled as its answer is checked doesn't leave the focus on ✕. Back
/// clicks `cancel`.
pub fn navigable<W: Widget>(
    s: &mut Spawner<'_, W>,
    me: Handle<W>,
    header: impl Into<NodeId>,
    cancel: Handle<Div>,
) {
    *s.component_mut::<NavGroup>(me).unwrap() = NavGroup::column().modal();
    *s.component_mut::<NavGroup>(header).unwrap() = NavGroup::row().entry(NavEntry::Last);
    s.on::<NavBack>(me, move |ctx, _| {
        let click = Clicked {
            contact: None,
            position: Point::ZERO,
        };
        ctx.emit(click, cancel);
    });
}

/// Whether keys have the focus on `input` or on `reveal`, its eye: the eye
/// then stays, though the field isn't being typed in.
pub fn keys_on_field<W: Widget>(
    ctx: &mut Context<'_, W>,
    input: Handle<Input>,
    reveal: Handle<Div>,
) -> bool {
    let window = ctx
        .at(input)
        .and_then(|c| c.component::<InWindow>().and_then(|w| w.0));
    let focus = ctx.resource::<NavFocus>();
    let item = window.and_then(|w| focus.focused(w));
    focus.is_visible() && (item == Some(input.id()) || item == Some(reveal.id()))
}

/// Shared bottom-sheet header chrome (`✕` + `TitleLarge` heading) built over a
/// caller-configured [`BottomSheetBuilder`].
pub(crate) struct BaseSheet {
    pub sheet: Handle<BottomSheet>,
    pub header: Handle<Div>,
    pub body: Handle<Div>,
    pub cancel: Handle<Div>,
    pub title: Handle<Text>,
}

/// Spawn `builder`, replace the default header with `✕ + title` (recoloured
/// live on theme changes), and return its parts.
pub(crate) fn spawn_base<W: Widget>(
    s: &mut Spawner<'_, W>,
    me: Handle<W>,
    builder: BottomSheetBuilder,
    close: SpriteId,
    title_text: &str,
) -> BaseSheet {
    let sheet = s.spawn(me, builder);
    let (header, body, sheet_title) = {
        let w = s.widget::<BottomSheet>(sheet).expect("the sheet is built");
        (w.header(), w.body(), w.title())
    };
    // Our title replaces the sheet's, which would sit before the ✕.
    restyle(s, sheet_title, LayoutStyle::hidden);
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

    let header_icon = Size::new(HEADER_ICON as f32, HEADER_ICON as f32);
    let cancel = s.spawn(header, div().style(tap_area()));
    let close_icon = s.spawn(
        cancel,
        icon(close)
            .size(header_icon)
            .color(s.color(ColorRole::OnSurface)),
    );
    s.on_theme(cancel, move |ctx| {
        let color = ctx.color(ColorRole::OnSurface);
        if let Some(mut ic) = ctx.at(close_icon) {
            ic.set_color(color);
        }
    });
    let title_large = s.typography(TextVariant::TitleLarge);
    let title = s.spawn(
        header,
        text(title_text)
            .variant(TextVariant::TitleLarge)
            .weight(FontWeight::Regular)
            .line_height(title_large.line_height)
            .letter_spacing(title_large.letter_spacing)
            .vertical_trim(VerticalTrim::CapHeight)
            .color(ColorRole::OnSurface)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis)
            // At the start, after ✕: the auto margin pushes any trailing action to the end.
            .style(LayoutStyle::default().margin(Insets::new(px(0.0), auto(), px(0.0), px(0.0)))),
    );
    navigable(s, me, header, cancel);
    BaseSheet {
        sheet,
        header,
        body,
        cancel,
        title,
    }
}

/// Spawn the full-screen dialog container style, bottom sheet, and `✕ / title / ✓`
/// header for `me`.
pub fn spawn<W: Widget>(
    s: &mut Spawner<'_, W>,
    me: Handle<W>,
    opts: SheetOptions<'_>,
) -> SheetChrome {
    *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
        .absolute()
        .inset(Insets::all(px(0.0)))
        .size(percent(100.0), percent(100.0));

    let builder = if opts.full_height {
        bottom_sheet().height(percent(100.0))
    } else {
        bottom_sheet()
    };
    let base = spawn_base(s, me, builder, opts.close, opts.title);
    restyle(s, base.body, |style| {
        let style = if opts.body_gap > 0.0 {
            style.row_gap(px(opts.body_gap))
        } else {
            style
        };
        style.padding(opts.body_padding.map(px))
    });

    let header_icon = Size::new(HEADER_ICON as f32, HEADER_ICON as f32);
    let ok_style = if opts.ok_hidden {
        tap_area().hidden()
    } else {
        tap_area()
    };
    let ok = s.spawn(base.header, div().style(ok_style));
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
    let ok_color = if opts.ok_enabled {
        s.color(ColorRole::OnSurface)
    } else {
        s.color(ColorRole::OnSurface).with_alpha(DISABLED_OPACITY)
    };
    let ok_icon = s.spawn(
        ok_circle,
        icon(opts.confirm).size(header_icon).color(ok_color),
    );
    s.on_theme(ok, move |ctx| {
        let bg = ctx.color(ColorRole::SurfaceContainerHighest);
        let fg = ctx.color(ColorRole::OnSurface);
        if let Some(mut circle) = ctx.at(ok_circle) {
            circle.set_background(bg);
        }
        if let Some(mut ic) = ctx.at(ok_icon) {
            let alpha = ic.me().color().a;
            ic.set_color(fg.with_alpha(alpha));
        }
    });

    SheetChrome {
        sheet: base.sheet,
        body: base.body.into(),
        cancel: base.cancel,
        title: base.title,
        ok,
        ok_icon,
    }
}

/// Spawn a masked password field (input, placeholder, trailing eye reveal slot,
/// and bottom underline) inside `parent`.
pub fn password_field<W: Widget>(
    s: &mut Spawner<'_, W>,
    parent: impl Into<NodeId>,
    placeholder: &str,
    eye_icon: SpriteId,
) -> PasswordField {
    let root = s.spawn(
        parent,
        div().style(LayoutStyle::default().column().width(percent(100.0))),
    );
    let field = s.spawn(
        root,
        div().style(LayoutStyle::default().relative().width(percent(100.0))),
    );
    let inset = px(Spacing::Space200.dp());
    let end_room = px(TAP);
    let font = s.font(FontWeight::Regular);
    // Same font size as the placeholder over it.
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
        text(placeholder)
            .variant(TextVariant::BodyLarge)
            .color(ColorRole::OnSurfaceVariant)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis),
    );
    // At the field's end, beside the input, so a press on it keeps the
    // field's focus. Left and Right are the field's while it is typed in, so
    // the eye is a group of its own: a stop for Tab.
    *s.component_mut::<NavGroup>(field).unwrap() = NavGroup::row();
    let end = s.spawn_with(field, div().style(end_style().row()), (NavGroup::row(),));
    let reveal = s.spawn(
        end,
        div().style(LayoutStyle::default().width(px(TAP)).center().hidden()),
    );
    let eye = slot_icon(s, reveal, eye_icon, ColorRole::OnSurface);
    // The underline's and the caret's colours are the owner's to keep:
    // they tell focus and errors apart.
    let line = s.spawn(
        root,
        div()
            .style(LayoutStyle::default().size(percent(100.0), px(STROKE)))
            .background(s.color(ColorRole::Primary)),
    );
    s.on_theme(root, move |ctx| {
        let on_surface = ctx.color(ColorRole::OnSurface);
        if let Some(mut inp) = ctx.at(input) {
            inp.set_color(on_surface);
        }
    });
    PasswordField {
        root,
        field,
        input,
        placeholder,
        reveal,
        eye,
        line,
    }
}

/// At a field's right end, as tall as it.
fn end_style() -> LayoutStyle {
    LayoutStyle::default()
        .absolute()
        .inset(Insets::new(px(0.0), px(0.0), px(0.0), auto()))
}

/// Spawn a hidden trailing icon slot (e.g. an error alert) on
/// [`PasswordField::field`], its icon in `color` as the theme changes (at
/// the opacity its owner gave it).
pub fn end_slot<W: Widget>(
    s: &mut Spawner<'_, W>,
    field: Handle<Div>,
    sprite: SpriteId,
    color: ColorRole,
) -> (Handle<Div>, Handle<Icon>) {
    let slot = s.spawn(
        field,
        div().style(end_style().width(px(TAP)).center().hidden()),
    );
    let icon = slot_icon(s, slot, sprite, color);
    (slot, icon)
}

/// The icon of a slot at a field's end, in `color` as the theme changes.
fn slot_icon<W: Widget>(
    s: &mut Spawner<'_, W>,
    slot: Handle<Div>,
    sprite: SpriteId,
    color: ColorRole,
) -> Handle<Icon> {
    let icon = s.spawn(slot, icon(sprite).color(s.color(color)));
    s.on_theme(slot, move |ctx| {
        let fg = ctx.color(color);
        if let Some(mut ic) = ctx.at(icon) {
            let alpha = ic.me().color().a;
            ic.set_color(fg.with_alpha(alpha));
        }
    });
    icon
}

/// Spawn the small status/error note under a [`PasswordField`]'s underline.
pub fn field_note<W: Widget>(
    s: &mut Spawner<'_, W>,
    root: Handle<Div>,
    color: ColorRole,
) -> Handle<Text> {
    let inset = px(Spacing::Space200.dp());
    s.spawn(
        root,
        text("").variant(TextVariant::BodySmall).color(color).style(
            LayoutStyle::default().padding(Insets::new(
                px(Spacing::Space100.dp()),
                inset,
                px(0.0),
                inset,
            )),
        ),
    )
}
