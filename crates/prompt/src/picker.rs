//! Reusable in-window selection bottom sheet: a dimmed scrim, a bottom sheet
//! with `✕` and a title, and a vertical scrolling list of selectable rows.
//!
//! Spawn [`PickerSheetBuilder`] once as a child of a full-screen container.
//! Emit [`OpenPicker`] at it to populate and show the sheet, [`ClosePicker`]
//! to dismiss it programmatically, and handle [`PickerSelected`] /
//! [`PickerClosed`] on it. One sheet can serve several triggers via `tag`.
//!
//! A tap on a row picks it, unless the sheet is built with
//! [`PickerSheetBuilder::confirm`]: then a tap only selects the row, and the
//! footer's confirm button picks the selected one.
//!
//! Without a pointer, the focus starts on the picked row, and Back does what
//! ✕ does. Where a tap only selects, so does Enter, which then goes on to the
//! confirm button.

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, BottomSheetStyle, Button, ButtonBuilder, ButtonContextExt,
    ButtonSize, ButtonVariant, SheetClosed, Text, TextBuilder, TextContextExt, TextOverflow,
    TextVariant, bottom_sheet, button, text,
};
use mecha_wayland::prelude::*;

use crate::sheet::{restyle, spawn_base};

/// Backdrop opacity behind the sheet, matching the shell's prompt scrim.
const SCRIM_OPACITY: f32 = 0.85;
/// Row touch height.
const ROW_HEIGHT: f32 = 56.0;
/// Leading icon size, of a row's or the subject's: an app's icon, or a
/// glyph, in a box at the left edge (16px margin, text at 56). A sprite
/// loaded larger is drawn downscaled, so hosts load them at this size.
pub const ICON: u32 = 24;
const ROW_ICON: f32 = ICON as f32;
/// The trailing radio's slot, centred on the row's right edge: a 40px box
/// ending 20px from the sheet edge…
const RADIO_SLOT: f32 = 40.0;
/// …and the radio glyph inside it: a 24px SVG whose ring spans 20px.
const RADIO: f32 = 24.0;
/// Maximum share of the parent height the sheet takes before scrolling.
const MAX_HEIGHT: f32 = 75.0;
/// The footer buttons' height.
const BUTTON_HEIGHT: f32 = 44.0;
/// The subject row's least height: its two lines, with room.
const SUBJECT_HEIGHT: f32 = 44.0;

/// A row's leading icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerIcon {
    /// A tinted glyph sprite: `OnSurface` on the picked row,
    /// `OnSurfaceVariant` on the others.
    Sprite(SpriteId),
    /// A full-colour image sprite, drawn untinted (an app's icon).
    Image(SpriteId),
    /// A tinted glyph sprite, always `OnSurfaceVariant` (a generic
    /// app glyph, for an entry with no icon of its own).
    Glyph(SpriteId),
}

impl From<SpriteId> for PickerIcon {
    fn from(sprite: SpriteId) -> Self {
        Self::Sprite(sprite)
    }
}

/// One selectable option in a [`PickerSheet`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerItem {
    /// Primary row label.
    pub label: String,
    /// Secondary row label, under the primary.
    pub detail: Option<String>,
    /// Optional leading icon.
    pub icon: Option<PickerIcon>,
    /// Whether this item is currently active (highlighted, with a
    /// filled radio).
    pub selected: bool,
}

impl PickerItem {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            detail: None,
            icon: None,
            selected: false,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<PickerIcon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

/// What the pick is for, in a row under the title: the file or link being
/// opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerSubject {
    /// A glyph, tinted like the text.
    pub icon: Option<SpriteId>,
    pub label: String,
    /// Under the label: what it is, and how big.
    pub detail: Option<String>,
}

/// Populate and show a [`PickerSheet`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPicker {
    /// Caller-chosen tag echoed back in [`PickerSelected`] and [`PickerClosed`].
    pub tag: u32,
    pub title: String,
    /// What the pick is for, under the title. `None` shows nothing there.
    pub subject: Option<PickerSubject>,
    /// Said in place of the list when there is nothing to pick.
    pub empty: Option<String>,
    pub items: Vec<PickerItem>,
}
impl Event for OpenPicker {}

/// Dismiss a [`PickerSheet`] programmatically. Emits [`PickerClosed`] if it
/// was open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClosePicker;
impl Event for ClosePicker {}

/// The user tapped a row in the [`PickerSheet`]; the sheet has already closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickerSelected {
    pub tag: u32,
    pub index: usize,
}
impl Event for PickerSelected {}

/// The [`PickerSheet`] closed without a selection by being cancelled:
/// ✕, [`ClosePicker`], or a tag switch. Distinct from
/// [`PickerDismissed`], so a host may handle giving up separately;
/// treating them alike is the usual default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickerClosed {
    pub tag: u32,
}
impl Event for PickerClosed {}

/// The sheet was dismissed without a selection: a tap on its scrim, or
/// dragging it down, on a sheet built dismissable (see
/// [`PickerSheetBuilder::dismissable`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickerDismissed {
    pub tag: u32,
}
impl Event for PickerDismissed {}

/// Internal row-to-sheet notification when a [`PickerRow`] is clicked.
struct RowPicked {
    index: usize,
    by_key: bool,
}
impl Event for RowPicked {}

/// Sheet-to-row: show whether the row is the selected one.
struct SetSelected(bool);
impl Event for SetSelected {}

/// The footer's labels, for a sheet that picks on confirm.
#[derive(Debug, Clone)]
struct Confirm {
    cancel: String,
    confirm: String,
}

/// Builder for a reusable [`PickerSheet`] overlay.
#[derive(Debug, Clone)]
pub struct PickerSheetBuilder {
    /// ✕ icon for the header, [`crate::sheet::HEADER_ICON`] pixels high.
    pub close: SpriteId,
    /// Radio with a filled centre, for the row that is picked.
    pub radio_selected: SpriteId,
    /// Empty radio ring, for the rows that are not.
    pub radio_unselected: SpriteId,
    /// Whether a tap on the scrim, or dragging the sheet down, dismisses
    /// it (as ✕ does). Off, only ✕ and [`ClosePicker`] close it.
    pub dismissable: bool,
    confirm: Option<Confirm>,
    full_height: bool,
}

impl PickerSheetBuilder {
    pub fn new(close: SpriteId, radio_selected: SpriteId, radio_unselected: SpriteId) -> Self {
        Self {
            close,
            radio_selected,
            radio_unselected,
            dismissable: true,
            confirm: None,
            full_height: false,
        }
    }

    pub fn dismissable(mut self, dismissable: bool) -> Self {
        self.dismissable = dismissable;
        self
    }

    /// Pick on confirm: a tap selects a row, and a footer of `cancel` and
    /// `confirm` buttons gives up or picks the selected row. The first
    /// row is selected unless an item says otherwise.
    pub fn confirm(mut self, cancel: impl Into<String>, confirm: impl Into<String>) -> Self {
        self.confirm = Some(Confirm {
            cancel: cancel.into(),
            confirm: confirm.into(),
        });
        self
    }

    /// Let the sheet grow to the parent's full height, instead of to a
    /// share of it: in a prompt's window, up to the status bar.
    pub fn full_height(mut self) -> Self {
        self.full_height = true;
        self
    }
}

impl Build for PickerSheetBuilder {
    type Widget = PickerSheet;
}

/// Full-parent overlay hosting a scrim and a bottom sheet of selectable rows.
/// Starts hidden; emit [`OpenPicker`] at it to show.
pub struct PickerSheet {
    dismissable: bool,
    radios: Radios,
    nodes: Nodes,
    rows: Vec<Handle<PickerRow>>,
    /// The row a confirm would pick.
    selected: Option<usize>,
    tag: Option<u32>,
}

/// The sheet's parts that [`OpenPicker`] fills in.
#[derive(Clone, Copy)]
struct Nodes {
    sheet: Handle<BottomSheet>,
    cancel: Handle<Div>,
    title: Handle<Text>,
    subject: SubjectRow,
    empty: Handle<Text>,
    list: Handle<Scrollable>,
    /// Picking on confirm: the rule over the list, and the confirm button.
    confirm: Option<(Handle<Div>, Handle<Button>)>,
}

/// The row under the title showing [`OpenPicker::subject`].
#[derive(Clone, Copy)]
struct SubjectRow {
    row: Handle<Div>,
    icon: Handle<Icon>,
    label: Handle<Text>,
    detail: Handle<Text>,
}

/// The radio glyphs, filled and empty.
#[derive(Clone, Copy)]
struct Radios {
    on: SpriteId,
    off: SpriteId,
}

impl Radios {
    fn sprite(self, selected: bool) -> SpriteId {
        if selected { self.on } else { self.off }
    }
}

/// The style of a 1px rule across the sheet.
fn rule_style() -> LayoutStyle {
    LayoutStyle::default()
        .width(percent(100.0))
        .height(px(1.0))
        .shrink(0.0)
}

fn quad(color: Color) -> Paint {
    Paint::Quad(Quad::new(color))
}

fn display(shown: bool) -> Display {
    if shown {
        Display::Flex
    } else {
        Display::Hidden
    }
}

/// A row's left-to-right layout, at least `min_height` tall: the leading
/// icon at the 16px margin, then the text column at 56.
fn row_style(min_height: f32) -> LayoutStyle {
    LayoutStyle::default()
        .row()
        .align_items(Align::Center)
        .width(percent(100.0))
        .min_height(px(min_height))
        .shrink(0.0)
        .column_gap(px(Spacing::Space200.dp()))
}

/// The column holding a row's label and its detail.
fn words() -> DivBuilder {
    div().style(
        LayoutStyle::default()
            .column()
            .grow(1.0)
            .shrink(1.0)
            .min_width(px(0.0)),
    )
}

/// One line of a row's text, cut short with an ellipsis.
fn line(s: impl Into<String>, variant: TextVariant, color: ColorRole) -> TextBuilder {
    text(s)
        .variant(variant)
        .color(color)
        .max_lines(1)
        .overflow(TextOverflow::Ellipsis)
}

impl Widget for PickerSheet {
    type Builder = PickerSheetBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .hidden()
            .absolute()
            .inset(Insets::all(px(0.0)))
            .size(percent(100.0), percent(100.0));

        // From the sheet's top: the handle at y8, a 20px breath, then the
        // 32px header row (✕ button at x12, title at x56, centred on y48).
        let sheet_style = BottomSheetStyle {
            scrim: ColorRole::SurfaceContainerLowest,
            scrim_opacity: SCRIM_OPACITY,
            grip_padding_bottom: Spacing::Space250.dp(),
            header_min_height: Spacing::Space400.dp(),
            ..BottomSheetStyle::standard()
        };
        let max_height = if b.full_height { 100.0 } else { MAX_HEIGHT };
        let base = spawn_base(
            s,
            me,
            bottom_sheet()
                .style(sheet_style)
                .scrim(true)
                .dismissible(b.dismissable)
                .max_height(percent(max_height)),
            b.close,
            "",
        );
        // The header button: a 32px box at the sheet's left edge, 12px
        // before the title.
        restyle(s, base.header, |style| {
            style
                .column_gap(px(Spacing::Space150.dp()))
                .padding(Insets::new(
                    px(0.0),
                    px(Spacing::Space150.dp()),
                    px(0.0),
                    px(Spacing::Space150.dp()),
                ))
        });
        restyle(s, base.cancel, |style| {
            style.size(px(Spacing::Space400.dp()), px(Spacing::Space400.dp()))
        });
        // Below the header: 16px, then the subject, 12px, then the list.
        // The sheet ends 16px past the list.
        restyle(s, base.body, |style| {
            style
                .shrink(1.0)
                .min_height(px(0.0))
                .row_gap(px(Spacing::Space150.dp()))
                .padding(Insets::new(
                    px(Spacing::Space200.dp()),
                    px(0.0),
                    px(Spacing::Space200.dp()),
                    px(0.0),
                ))
        });
        let subject = spawn_subject(s, base.body, b.close);
        // The empty text runs at the sheet's 16px margin.
        let text_margin = LayoutStyle::default().padding(Insets::new(
            px(0.0),
            px(Spacing::Space200.dp()),
            px(0.0),
            px(Spacing::Space200.dp()),
        ));
        let empty = s.spawn(
            base.body,
            text("")
                .wrap(TextWrap::Word)
                .variant(TextVariant::BodyLarge)
                .color(ColorRole::OnSecondaryFixed)
                .style(text_margin.hidden()),
        );
        // Picking on confirm, the list runs on a fill from a rule 8px under
        // the subject to the footer's rule, over the buttons.
        let confirm = b.confirm.as_ref().map(|labels| {
            let rule = s.color(ColorRole::Outline);
            let list_top = s.spawn(base.body, div().style(rule_style()).background(rule));
            (labels, list_top)
        });
        let list = s.spawn(
            base.body,
            scrollable().style(
                LayoutStyle::default()
                    .block()
                    .width(percent(100.0))
                    .shrink(1.0)
                    .min_height(px(0.0)),
            ),
        );
        let confirm = confirm.map(|(labels, list_top)| {
            restyle(s, base.body, |style| {
                style.row_gap(px(0.0)).padding(Insets::new(
                    px(Spacing::Space200.dp()),
                    px(0.0),
                    px(0.0),
                    px(0.0),
                ))
            });
            restyle(s, subject.row, |style| {
                style.margin(Insets::new(
                    px(0.0),
                    px(0.0),
                    px(Spacing::Space100.dp()),
                    px(0.0),
                ))
            });
            restyle(s, list, |style| {
                style.padding(Insets::new(
                    px(Spacing::Space100.dp()),
                    px(0.0),
                    px(0.0),
                    px(0.0),
                ))
            });
            // With no list, the empty text stands between the subject and
            // the footer's rule: 16px clear of each.
            restyle(s, empty, |style| {
                style.padding(Insets::new(
                    px(Spacing::Space100.dp()),
                    px(Spacing::Space200.dp()),
                    px(Spacing::Space200.dp()),
                    px(Spacing::Space200.dp()),
                ))
            });
            *s.component_mut::<Paint>(list).unwrap() = quad(s.color(ColorRole::SurfaceContainer));
            let footer = s.widget::<BottomSheet>(base.sheet).unwrap().footer();
            let rule = s.color(ColorRole::Outline);
            let footer_top = s.spawn(footer, div().style(rule_style()).background(rule));
            let (cancel, confirm) = spawn_buttons(s, footer, labels);
            s.on::<Clicked>(cancel, |ctx, _| dismiss(ctx));
            s.on::<Clicked>(confirm, |ctx, _| {
                if let Some(index) = ctx.me().selected {
                    pick_index(ctx, index);
                }
            });
            s.on_theme(me, move |ctx| {
                let rule = ctx.color(ColorRole::Outline);
                for node in [list_top, footer_top] {
                    if let Some(mut n) = ctx.at(node) {
                        n.set_background(rule);
                    }
                }
                let fill = quad(ctx.color(ColorRole::SurfaceContainer));
                if let Some(mut n) = ctx.at(list) {
                    *n.component_mut::<Paint>().unwrap() = fill;
                }
            });
            (list_top, confirm)
        });

        s.on::<OpenPicker>(me, open);
        s.on::<ClosePicker>(me, |ctx, _| dismiss(ctx));
        s.clickable(base.cancel, |ctx, _| dismiss(ctx));
        s.on::<SheetClosed>(base.sheet, |ctx, _| {
            // A sheet that cannot be dismissed never closes this way;
            // if one somehow does, put it back rather than give up.
            let (dismissable, sheet) = (ctx.me().dismissable, ctx.me().nodes.sheet);
            if dismissable {
                dismiss_gesture(ctx);
            } else if let Some(mut s) = ctx.at(sheet) {
                s.open();
            }
        });
        s.on::<RowPicked>(me, pick);

        PickerSheet {
            dismissable: b.dismissable,
            radios: Radios {
                on: b.radio_selected,
                off: b.radio_unselected,
            },
            nodes: Nodes {
                sheet: base.sheet,
                cancel: base.cancel,
                title: base.title,
                subject,
                empty,
                list,
                confirm,
            },
            rows: Vec::new(),
            selected: None,
            tag: None,
        }
    }
}

/// The subject row, hidden until there is one: a 24px glyph at the 16px
/// margin, the label and its detail in the rows' text column, centred in
/// at least [`SUBJECT_HEIGHT`].
fn spawn_subject(
    s: &mut Spawner<'_, PickerSheet>,
    body: Handle<Div>,
    placeholder: SpriteId,
) -> SubjectRow {
    let row = s.spawn(
        body,
        div().style(
            row_style(SUBJECT_HEIGHT)
                .padding(Insets::new(
                    px(0.0),
                    px(Spacing::Space200.dp()),
                    px(0.0),
                    px(Spacing::Space200.dp()),
                ))
                .hidden(),
        ),
    );
    let icon = s.spawn(
        row,
        icon(placeholder)
            .size(Size::new(ROW_ICON, ROW_ICON))
            .color(s.color(ColorRole::OnSurface))
            .style(
                LayoutStyle::default()
                    .size(px(ROW_ICON), px(ROW_ICON))
                    .shrink(0.0),
            ),
    );
    let words = s.spawn(row, words());
    let label = s.spawn(
        words,
        line("", TextVariant::BodyLarge, ColorRole::OnSurface),
    );
    let detail = s.spawn(
        words,
        line("", TextVariant::BodyMedium, ColorRole::OnSecondaryFixed),
    );
    s.on_theme(row, move |ctx| {
        let color = ctx.color(ColorRole::OnSurface);
        if let Some(mut ic) = ctx.at(icon) {
            ic.set_color(color);
        }
    });
    SubjectRow {
        row,
        icon,
        label,
        detail,
    }
}

/// The footer under its rule: `cancel` outlined and `confirm` filled,
/// side by side, square, 44px high.
fn spawn_buttons(
    s: &mut Spawner<'_, PickerSheet>,
    footer: Handle<Div>,
    labels: &Confirm,
) -> (Handle<Button>, Handle<Button>) {
    let row = s.spawn_with(
        footer,
        div().style(
            LayoutStyle::default()
                .row()
                .column_gap(px(Spacing::Space150.dp()))
                .padding(Insets::new(
                    px(Spacing::Space100.dp()),
                    px(Spacing::Space200.dp()),
                    px(Spacing::Space200.dp()),
                    px(Spacing::Space200.dp()),
                )),
        ),
        // Down from the list goes to the one that picks.
        (NavGroup::row().entry(NavEntry::Last),),
    );
    // Large for its label; the height is the design's, not Large's. The
    // builder's style sizes the inner button; its outer node takes half
    // the row.
    let half = |s: &mut Spawner<'_, PickerSheet>, face: ButtonBuilder| {
        let b = s.spawn(
            row,
            face.size(ButtonSize::Large)
                .text_color(ColorRole::OnSurface)
                .radius(Corners::all(0.0))
                .style(
                    LayoutStyle::default()
                        .row()
                        .center()
                        .width(percent(100.0))
                        .height(px(BUTTON_HEIGHT)),
                ),
        );
        restyle(s, b, |_| {
            LayoutStyle::default()
                .grow(1.0)
                .shrink(1.0)
                .min_width(px(0.0))
                .flex_basis(px(0.0))
        });
        b
    };
    let cancel = half(
        s,
        button()
            .variant(ButtonVariant::Outlined)
            .label(labels.cancel.clone()),
    );
    let confirm = half(
        s,
        button()
            .variant(ButtonVariant::Filled)
            .label(labels.confirm.clone())
            .color(ColorRole::SurfaceContainerHighest),
    );
    (cancel, confirm)
}

fn clear_rows(ctx: &mut Context<'_, PickerSheet>) {
    for row in std::mem::take(&mut ctx.me().rows) {
        ctx.remove(row);
    }
}

fn hide(ctx: &mut Context<'_, PickerSheet>) {
    clear_rows(ctx);
    let sheet = ctx.me().nodes.sheet;
    if let Some(mut s) = ctx.at(sheet) {
        s.close();
    }
    ctx.set_display(Display::Hidden);
}

fn open(ctx: &mut Context<'_, PickerSheet>, e: &OpenPicker) {
    let me = ctx.handle();
    if let Some(prev) = ctx.me().tag.filter(|&prev| prev != e.tag) {
        ctx.emit(PickerClosed { tag: prev }, me);
    }
    clear_rows(ctx);
    let (nodes, radios) = {
        let p = ctx.me();
        (p.nodes, p.radios)
    };
    // Picking on confirm (see [`PickerSheetBuilder::confirm`]).
    let confirming = nodes.confirm.is_some();
    let selected = e
        .items
        .iter()
        .position(|item| item.selected)
        .or_else(|| (confirming && !e.items.is_empty()).then_some(0));
    ctx.me().tag = Some(e.tag);
    ctx.me().selected = selected;

    if let Some(mut t) = ctx.at(nodes.title) {
        t.set_text(e.title.clone());
    }
    show_subject(ctx, nodes.subject, e.subject.as_ref());
    if let Some(mut t) = ctx.at(nodes.empty) {
        t.set_display(display(e.items.is_empty() && e.empty.is_some()));
        t.set_text(e.empty.clone().unwrap_or_default());
    }
    if let Some(mut l) = ctx.at(nodes.list) {
        l.reset_scroll();
        l.set_display(if e.items.is_empty() {
            Display::Hidden
        } else {
            Display::Block
        });
    }
    if let Some((list_top, confirm)) = nodes.confirm {
        if let Some(mut rule) = ctx.at(list_top) {
            rule.set_display(display(!e.items.is_empty()));
        }
        if let Some(mut button) = ctx.at(confirm) {
            button.set_disabled(selected.is_none());
        }
    }

    let rows: Vec<Handle<PickerRow>> = e
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            ctx.spawn(
                nodes.list,
                PickerRowBuilder {
                    sheet: me,
                    index,
                    item: item.clone().selected(selected == Some(index)),
                    radios,
                },
            )
        })
        .collect();
    // On the picked row, else the first; with none, on ✕.
    let start = rows
        .get(selected.unwrap_or(0))
        .map_or(nodes.cancel.id(), |row| row.id());
    ctx.signal(FocusItem(start));
    ctx.me().rows = rows;

    if let Some(mut s) = ctx.at(nodes.sheet) {
        s.open();
    }
    ctx.set_display(Display::Flex);
}

fn dismiss(ctx: &mut Context<'_, PickerSheet>) {
    let Some(tag) = ctx.me().tag.take() else {
        return;
    };
    hide(ctx);
    let me = ctx.handle();
    ctx.emit(PickerClosed { tag }, me);
}

/// The sheet was dismissed by gesture (scrim tap or drag down), as
/// opposed to cancelled: the sheet is already down, so just hide and
/// say so, separately.
fn dismiss_gesture(ctx: &mut Context<'_, PickerSheet>) {
    let Some(tag) = ctx.me().tag.take() else {
        return;
    };
    hide(ctx);
    let me = ctx.handle();
    ctx.emit(PickerDismissed { tag }, me);
}

/// Fill in the subject row, or hide it with no subject.
fn show_subject(
    ctx: &mut Context<'_, PickerSheet>,
    row: SubjectRow,
    subject: Option<&PickerSubject>,
) {
    if let Some(mut r) = ctx.at(row.row) {
        r.set_display(display(subject.is_some()));
    }
    let Some(subject) = subject else {
        return;
    };
    if let Some(mut ic) = ctx.at(row.icon) {
        if let Some(sprite) = subject.icon {
            ic.set_sprite(sprite);
        }
        ic.set_display(display(subject.icon.is_some()));
    }
    if let Some(mut t) = ctx.at(row.label) {
        t.set_text(subject.label.clone());
    }
    if let Some(mut t) = ctx.at(row.detail) {
        t.set_display(display(subject.detail.is_some()));
        t.set_text(subject.detail.clone().unwrap_or_default());
    }
}

/// A tapped row: picked, or only selected when picking on confirm.
fn pick(ctx: &mut Context<'_, PickerSheet>, e: &RowPicked) {
    let Some((_, confirm)) = ctx.me().nodes.confirm else {
        pick_index(ctx, e.index);
        return;
    };
    if e.by_key {
        ctx.signal(FocusItem(confirm.id()));
    }
    let prev = ctx.me().selected.replace(e.index);
    if prev == Some(e.index) {
        return;
    }
    let rows = &ctx.me().rows;
    let changed = [
        prev.and_then(|i| rows.get(i)).map(|&row| (row, false)),
        rows.get(e.index).map(|&row| (row, true)),
    ];
    for (row, selected) in changed.into_iter().flatten() {
        ctx.emit(SetSelected(selected), row);
    }
}

fn pick_index(ctx: &mut Context<'_, PickerSheet>, index: usize) {
    let Some(tag) = ctx.me().tag.take() else {
        return;
    };
    hide(ctx);
    let me = ctx.handle();
    ctx.emit(PickerSelected { tag, index }, me);
}

/// A row's leading icon, by how it is tinted (see [`PickerIcon`]).
#[derive(Clone, Copy)]
enum Leading {
    Sprite(Handle<Icon>),
    Glyph(Handle<Icon>),
    /// Untinted, so never recoloured.
    Image,
}

struct PickerRow {
    sheet: Handle<PickerSheet>,
    index: usize,
    selected: bool,
    leading: Option<Leading>,
    radio: Handle<Icon>,
    radios: Radios,
}

struct PickerRowBuilder {
    sheet: Handle<PickerSheet>,
    index: usize,
    item: PickerItem,
    radios: Radios,
}

impl Build for PickerRowBuilder {
    type Widget = PickerRow;
}

/// A row's colours, picked or not.
struct RowColors {
    background: Option<ColorRole>,
    /// A [`PickerIcon::Sprite`]'s tint.
    sprite: ColorRole,
    radio: ColorRole,
}

impl RowColors {
    fn of(selected: bool) -> Self {
        if selected {
            Self {
                background: Some(ColorRole::SurfaceContainerHigh),
                sprite: ColorRole::OnSurface,
                radio: ColorRole::Primary,
            }
        } else {
            Self {
                background: None,
                sprite: ColorRole::OnSurfaceVariant,
                radio: ColorRole::OnSurfaceVariant,
            }
        }
    }
}

fn sync_row_theme(ctx: &mut Context<'_, PickerRow>) {
    let (selected, leading, radio) = {
        let r = ctx.me();
        (r.selected, r.leading, r.radio)
    };
    let colors = RowColors::of(selected);
    *ctx.component_mut::<Paint>().unwrap() = colors
        .background
        .map_or(Paint::None, |role| quad(ctx.color(role)));
    let tint = match leading {
        Some(Leading::Sprite(ic)) => Some((ic, colors.sprite)),
        Some(Leading::Glyph(ic)) => Some((ic, ColorRole::OnSurfaceVariant)),
        Some(Leading::Image) | None => None,
    };
    if let Some((ic, role)) = tint {
        let color = ctx.color(role);
        if let Some(mut h) = ctx.at(ic) {
            h.set_color(color);
        }
    }
    let color = ctx.color(colors.radio);
    if let Some(mut h) = ctx.at(radio) {
        h.set_color(color);
    }
}

impl Widget for PickerRow {
    type Builder = PickerRowBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        let selected = b.item.selected;
        let colors = RowColors::of(selected);
        *s.component_mut::<LayoutStyle>(me).unwrap() = row_style(ROW_HEIGHT).padding(Insets::new(
            px(Spacing::Space100.dp()),
            px(Spacing::Space250.dp()),
            px(Spacing::Space100.dp()),
            px(Spacing::Space200.dp()),
        ));
        if let Some(role) = colors.background {
            *s.component_mut::<Paint>(me).unwrap() = quad(s.color(role));
        }

        let leading = b.item.icon.map(|which| match which {
            PickerIcon::Sprite(sprite) => Leading::Sprite(
                s.spawn(
                    me,
                    icon(sprite)
                        .size(Size::new(ROW_ICON, ROW_ICON))
                        .color(s.color(colors.sprite)),
                ),
            ),
            PickerIcon::Glyph(sprite) => Leading::Glyph(
                s.spawn(
                    me,
                    icon(sprite)
                        .size(Size::new(ROW_ICON, ROW_ICON))
                        .color(s.color(ColorRole::OnSurfaceVariant)),
                ),
            ),
            PickerIcon::Image(sprite) => {
                s.spawn(
                    me,
                    image(sprite).style(
                        LayoutStyle::default()
                            .size(px(ROW_ICON), px(ROW_ICON))
                            .shrink(0.0),
                    ),
                );
                Leading::Image
            }
        });

        let words = s.spawn(me, words());
        s.spawn(
            words,
            line(b.item.label, TextVariant::BodyLarge, ColorRole::OnSurface),
        );
        if let Some(detail) = b.item.detail {
            s.spawn(
                words,
                line(detail, TextVariant::BodySmall, ColorRole::OnSecondaryFixed),
            );
        }

        // Every row carries its radio: filled when picked, an empty ring
        // when not, centred in a 40px slot at the row's right edge.
        let radio_slot = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .size(px(RADIO_SLOT), px(RADIO_SLOT))
                    .shrink(0.0)
                    .center(),
            ),
        );
        let radio = s.spawn(
            radio_slot,
            icon(b.radios.sprite(selected))
                .size(Size::new(RADIO, RADIO))
                .color(s.color(colors.radio)),
        );

        s.on_theme(me, sync_row_theme);
        s.on::<SetSelected>(me, |ctx, e| {
            let (radio, sprite) = {
                let r = ctx.me();
                r.selected = e.0;
                (r.radio, r.radios.sprite(e.0))
            };
            if let Some(mut ic) = ctx.at(radio) {
                ic.set_sprite(sprite);
            }
            sync_row_theme(ctx);
        });
        s.clickable(me, |ctx, e| {
            let by_key = e.contact.is_none();
            let (sheet, index) = {
                let r = ctx.me();
                (r.sheet, r.index)
            };
            ctx.emit(RowPicked { index, by_key }, sheet);
        });

        PickerRow {
            sheet: b.sheet,
            index: b.index,
            selected,
            leading,
            radio,
            radios: b.radios,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mecha_wayland::mechanix_widgets::prelude::{FontBook, Text as WidgetText};
    use mecha_wayland::prelude::Text as NativeText;

    #[derive(Default)]
    struct Log {
        selected: Vec<PickerSelected>,
        closed: Vec<PickerClosed>,
        dismissed: Vec<PickerDismissed>,
        behind_clicks: usize,
    }
    impl Resource for Log {}

    struct Host {
        picker: Handle<PickerSheet>,
    }

    struct HostBuilder {
        close: SpriteId,
        radio_selected: SpriteId,
        radio_unselected: SpriteId,
        dismissable: bool,
        confirm: bool,
    }

    impl Build for HostBuilder {
        type Widget = Host;
    }

    impl Widget for Host {
        type Builder = HostBuilder;
        fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
            *s.component_mut::<LayoutStyle>(me).unwrap() =
                LayoutStyle::default().size(px(393.0), px(451.0));
            let behind = s.spawn(
                me,
                div().style(
                    LayoutStyle::default()
                        .absolute()
                        .inset(Insets::all(px(0.0)))
                        .size(percent(100.0), percent(100.0)),
                ),
            );
            s.on::<Clicked>(behind, |ctx, _| {
                ctx.resource_mut::<Log>().behind_clicks += 1;
            });
            let mut builder =
                PickerSheetBuilder::new(b.close, b.radio_selected, b.radio_unselected)
                    .dismissable(b.dismissable);
            if b.confirm {
                builder = builder.confirm("CANCEL", "OPEN").full_height();
            }
            let picker = s.spawn(me, builder);
            s.on::<PickerSelected>(picker, |ctx, e| {
                ctx.resource_mut::<Log>().selected.push(*e);
            });
            s.on::<PickerClosed>(picker, |ctx, e| {
                ctx.resource_mut::<Log>().closed.push(*e);
            });
            s.on::<PickerDismissed>(picker, |ctx, e| {
                ctx.resource_mut::<Log>().dismissed.push(*e);
            });
            Host { picker }
        }
    }

    fn setup() -> (App, NodeId, Handle<PickerSheet>) {
        setup_with(true, false)
    }

    fn setup_confirm() -> (App, NodeId, Handle<PickerSheet>) {
        setup_with(false, true)
    }

    /// A 1px glyph.
    fn one_px(atlas: &mut Atlas) -> SpriteId {
        atlas
            .insert(
                Class::Icon,
                &Bitmap {
                    width: 1,
                    height: 1,
                    format: Format::R8,
                    pixels: vec![255],
                },
            )
            .unwrap()
    }

    fn setup_with(dismissable: bool, confirm: bool) -> (App, NodeId, Handle<PickerSheet>) {
        let mut app = App::new();
        app.add_module(LayoutModule)
            .add_module(WindowModule)
            .add_module(PaintModule)
            .add_module(InteractivityModule)
            .add_module(AnimationModule)
            .add_module(ScrollModule)
            .add_module(NavigationModule)
            .add_module(MechanixTheme::dark());
        let mut atlas = Atlas::new();
        let font = atlas.add_font(assets::fonts::GEIST_MONO).unwrap();
        let icon = one_px(&mut atlas);
        app.insert_resource(atlas);
        app.insert_resource(FontBook::new(font));
        app.init_resource::<Log>();
        let root = app.root();
        let win = app
            .spawn(
                root,
                window().layout(LayoutStyle::default().size(px(393.0), px(451.0))),
            )
            .id();
        let host = app.spawn(
            win,
            HostBuilder {
                close: icon,
                radio_selected: icon,
                radio_unselected: icon,
                dismissable,
                confirm,
            },
        );
        let picker = app.widget::<Host>(host).unwrap().picker;
        app.tick();
        (app, win, picker)
    }

    /// Open with `items`, titled `title`, and nothing else.
    fn opening(tag: u32, title: &str, items: Vec<PickerItem>) -> OpenPicker {
        OpenPicker {
            tag,
            title: title.into(),
            subject: None,
            empty: None,
            items,
        }
    }

    /// The `W`s under `node`, in tree order.
    fn inside<W: Widget>(app: &App, node: impl Into<NodeId>) -> Vec<NodeId> {
        app.descendants(node)
            .filter(|&id| app.widget::<W>(id).is_some())
            .collect()
    }

    fn text_of(app: &App, h: impl Into<NodeId>) -> String {
        let native = app.widget::<WidgetText>(h.into()).unwrap().native();
        app.widget::<NativeText>(native)
            .unwrap()
            .props
            .string
            .clone()
    }

    fn shown(app: &App, node: impl Into<NodeId>) -> bool {
        app.component::<LayoutStyle>(node.into()).unwrap().display == Display::Flex
    }

    fn emit<E: Event>(app: &mut App, node: impl Into<NodeId>, e: E) {
        app.emit(e, node.into());
        app.flush();
        app.tick();
    }

    fn touch_tap(app: &mut App, win: NodeId, pos: Point) {
        for phase in [
            ContactPhase::Moved,
            ContactPhase::Pressed,
            ContactPhase::Released,
        ] {
            app.signal(ContactInput {
                window: win,
                contact: ContactId::Touch(0),
                phase,
                position: pos,
                time: 0,
            });
            app.flush();
        }
        app.tick();
    }

    #[test]
    fn stacks_vertically_blocks_behind_and_emits_selection() {
        let (mut app, win, picker) = setup();
        assert!(!shown(&app, picker));

        let items = vec![
            PickerItem::new("Mechanix").selected(true),
            PickerItem::new("Sway"),
        ];
        emit(&mut app, picker, opening(7, "Session", items));
        assert!(shown(&app, picker));
        let p = app.widget::<PickerSheet>(picker).unwrap();
        assert_eq!(text_of(&app, p.nodes.title), "Session");
        assert_eq!(p.rows.len(), 2);
        let r0 = p.rows[0];
        let r1 = p.rows[1];
        // Every row carries a radio, picked or not: the picked row's is
        // tinted for selection, the other's is not.
        let radio0 = app.widget::<PickerRow>(r0).unwrap().radio;
        let radio1 = app.widget::<PickerRow>(r1).unwrap().radio;
        let icon0 = app.widget::<Icon>(radio0).unwrap();
        let icon1 = app.widget::<Icon>(radio1).unwrap();
        assert_eq!(icon0.size(), Size::new(RADIO, RADIO));
        assert_eq!(icon1.size(), Size::new(RADIO, RADIO));
        assert_ne!(icon0.color(), icon1.color());

        // Rows stack vertically at full sheet width, with no gap between.
        let b0 = app.component::<ComputedLayout>(r0).unwrap().rect;
        let b1 = app.component::<ComputedLayout>(r1).unwrap().rect;
        assert!((b1.y() - b0.bottom()).abs() < 1.0, "r0={b0:?} r1={b1:?}");
        assert!((b0.height() - ROW_HEIGHT).abs() < 1.0, "r0={b0:?}");
        assert!((b0.width() - 393.0).abs() < 1.0, "r0={b0:?}");
        assert!((b1.width() - 393.0).abs() < 1.0, "r1={b1:?}");

        // Real touch tap on row 1 selects Sway and does NOT click through to `behind`.
        let at = center(&app, r1);
        touch_tap(&mut app, win, at);
        assert!(!shown(&app, picker));
        assert_eq!(
            app.resource::<Log>().selected,
            vec![PickerSelected { tag: 7, index: 1 }]
        );
        assert_eq!(
            app.resource::<Log>().behind_clicks,
            0,
            "tapping a row must not leak through to underlying siblings"
        );
    }

    #[test]
    fn scrim_tap_dismisses_without_clicking_behind() {
        let (mut app, win, picker) = setup();
        let items = vec![PickerItem::new("mecha")];
        emit(&mut app, picker, opening(1, "Account", items));
        touch_tap(&mut app, win, Point::new(50.0, 20.0));
        assert!(!shown(&app, picker));
        // A scrim tap dismisses, separately from cancelling by ✕.
        assert_eq!(
            app.resource::<Log>().dismissed,
            vec![PickerDismissed { tag: 1 }]
        );
        assert!(app.resource::<Log>().closed.is_empty());
        assert_eq!(
            app.resource::<Log>().behind_clicks,
            0,
            "scrim tap must not leak through to underlying siblings"
        );
    }

    #[test]
    fn scrim_tap_keeps_a_non_dismissable_picker_open() {
        let (mut app, win, picker) = setup_with(false, false);
        let items = vec![PickerItem::new("Viewer")];
        emit(&mut app, picker, opening(1, "Open with", items));
        touch_tap(&mut app, win, Point::new(50.0, 20.0));
        assert!(shown(&app, picker), "the scrim tap gave nothing up");
        assert!(app.resource::<Log>().closed.is_empty());
        assert!(app.resource::<Log>().dismissed.is_empty());
        assert_eq!(app.resource::<Log>().behind_clicks, 0);
        // ✕ still closes it.
        emit(&mut app, picker, ClosePicker);
        assert!(!shown(&app, picker));
        assert_eq!(app.resource::<Log>().closed, vec![PickerClosed { tag: 1 }]);
    }

    #[test]
    fn close_picker_event_and_tag_switch_emit_closed() {
        let (mut app, _, picker) = setup();
        let items = vec![PickerItem::new("mecha")];
        emit(&mut app, picker, opening(1, "User", items));
        // Switching to a different tag while open emits PickerClosed for tag 1.
        let items = vec![PickerItem::new("Mechanix")];
        emit(&mut app, picker, opening(2, "Session", items));
        assert_eq!(app.resource::<Log>().closed, vec![PickerClosed { tag: 1 }]);

        emit(&mut app, picker, ClosePicker);
        emit(&mut app, picker, ClosePicker);
        assert!(!shown(&app, picker));
        assert_eq!(
            app.resource::<Log>().closed,
            vec![PickerClosed { tag: 1 }, PickerClosed { tag: 2 }]
        );
    }

    #[test]
    fn theme_change_recolors_open_rows() {
        let (mut app, _, picker) = setup();
        let items = vec![PickerItem::new("Mechanix").selected(true)];
        emit(&mut app, picker, opening(1, "Session", items));
        let row = app.widget::<PickerSheet>(picker).unwrap().rows[0];
        let dark_bg = app.component::<Paint>(row).unwrap().clone();
        app.set_theme(MechanixTheme::light());
        app.flush();
        app.tick();
        let light_bg = app.component::<Paint>(row).unwrap().clone();
        assert_ne!(dark_bg, light_bg);
    }

    #[test]
    fn subject_detail_and_empty_show() {
        let (mut app, _, picker) = setup();
        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 1,
                title: "Open with".into(),
                subject: Some(PickerSubject {
                    icon: None,
                    label: "photo.png".into(),
                    detail: Some("PNG image · 1.4 MB".into()),
                }),
                empty: Some("No installed app can open this".into()),
                items: vec![PickerItem::new("Viewer").detail("Image viewer")],
            },
        );
        let p = app.widget::<PickerSheet>(picker).unwrap();
        assert!(shown(&app, p.nodes.subject.row));
        assert_eq!(text_of(&app, p.nodes.subject.label), "photo.png");
        assert_eq!(text_of(&app, p.nodes.subject.detail), "PNG image · 1.4 MB");
        assert!(!shown(&app, p.nodes.empty));
        // The detail line renders under the name.
        let row = p.rows[0];
        let texts: Vec<String> = inside::<WidgetText>(&app, row)
            .into_iter()
            .map(|id| text_of(&app, id))
            .collect();
        assert_eq!(texts, ["Viewer", "Image viewer"]);
        assert!(
            app.widget::<Icon>(app.widget::<PickerRow>(row).unwrap().radio)
                .is_some()
        );

        // No items: the empty text shows instead of the list.
        let open = OpenPicker {
            empty: Some("No installed app can open this".into()),
            ..opening(1, "Open with", vec![])
        };
        emit(&mut app, picker, open);
        let p = app.widget::<PickerSheet>(picker).unwrap();
        assert!(!shown(&app, p.nodes.subject.row));
        assert!(shown(&app, p.nodes.empty));
        assert_eq!(
            text_of(&app, p.nodes.empty),
            "No installed app can open this"
        );
        assert!(!shown(&app, p.nodes.list));
    }

    #[test]
    fn picker_geometry() {
        let (mut app, _, picker) = setup();
        let glyph = one_px(&mut app.resource_mut::<Atlas>());
        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 1,
                title: "Choose app".into(),
                subject: Some(PickerSubject {
                    icon: Some(glyph),
                    label: "Select an app.".into(),
                    detail: None,
                }),
                empty: None,
                items: vec![
                    PickerItem::new("Browser")
                        .detail("Comet docs")
                        .icon(glyph)
                        .selected(true),
                    PickerItem::new("Notes").detail("Meeting notes").icon(glyph),
                ],
            },
        );
        let p = app.widget::<PickerSheet>(picker).unwrap();
        let header = app.widget::<BottomSheet>(p.nodes.sheet).unwrap().header();
        let (_, rel) = sheet_rel(&app, picker);
        let (rows, radio0, leading0) = {
            let rw = app.widget::<PickerRow>(p.rows[0]).unwrap();
            let leading = match rw.leading {
                Some(Leading::Sprite(h)) => Some(h.id()),
                _ => None,
            };
            (p.rows.clone(), rw.radio.id(), leading)
        };
        // The picker's geometry from the sheet's top: header row at y32
        // with the title at x56, the subject's 44px row at y80 (its one
        // line centred, at x56), first row at y136, rows 56 tall and
        // adjacent, the icon box 24 at x16, row text at x56, and the radio
        // glyph box 24 at x341.
        let (_, header_y, _, header_h) = rel(&app, header.id());
        assert_eq!((header_y, header_h), (32.0, 32.0));
        assert_eq!(rel(&app, p.nodes.title.id()).0, 56.0);
        let (label_x, label_y, _, _) = rel(&app, p.nodes.subject.label.id());
        assert_eq!((label_x, label_y), (56.0, 92.0));
        let (row0_x, row0_y, _, row0_h) = rel(&app, rows[0].id());
        assert_eq!((row0_x, row0_y, row0_h), (0.0, 136.0, ROW_HEIGHT));
        assert_eq!(rel(&app, rows[1].id()).1, 192.0);
        assert_eq!(rel(&app, radio0), (341.0, 152.0, RADIO, RADIO));
        assert_eq!(
            rel(&app, leading0.expect("the row's icon")),
            (16.0, 152.0, ROW_ICON, ROW_ICON)
        );
        let text_ids = inside::<WidgetText>(&app, rows[0]);
        assert!(!text_ids.is_empty());
        for id in text_ids {
            assert_eq!(rel(&app, id).0, 56.0, "row text at the text column");
        }
    }

    fn center(app: &App, node: impl Into<NodeId>) -> Point {
        let r = app.component::<ComputedLayout>(node.into()).unwrap().rect;
        Point::new(r.x() + r.width() / 2.0, r.y() + r.height() / 2.0)
    }

    /// A node's x, y, width and height.
    type Bounds = (f32, f32, f32, f32);

    /// The sheet's rect, and a node's bounds from its top-left.
    fn sheet_rel(
        app: &App,
        picker: Handle<PickerSheet>,
    ) -> (Rect, impl Fn(&App, NodeId) -> Bounds + use<>) {
        let sheet = app.widget::<PickerSheet>(picker).unwrap().nodes.sheet;
        let surface = app.widget::<BottomSheet>(sheet).unwrap().surface();
        let origin = app.component::<ComputedLayout>(surface).unwrap().rect;
        let rel = move |app: &App, n: NodeId| {
            let r = app.component::<ComputedLayout>(n).unwrap().rect;
            (
                r.x() - origin.x(),
                r.y() - origin.y(),
                r.width(),
                r.height(),
            )
        };
        (origin, rel)
    }

    /// A file to open, and `n` apps to open it with.
    fn open_with(app: &mut App, n: usize) -> OpenPicker {
        OpenPicker {
            tag: 3,
            title: "Open with".into(),
            subject: Some(PickerSubject {
                icon: Some(one_px(&mut app.resource_mut::<Atlas>())),
                label: "photo.png".into(),
                detail: Some("PNG image · 1.4 MB".into()),
            }),
            empty: None,
            items: (0..n)
                .map(|i| PickerItem::new(format!("App {i}")))
                .collect(),
        }
    }

    /// The footer's cancel and confirm buttons.
    fn footer_buttons(app: &App, picker: Handle<PickerSheet>) -> (NodeId, NodeId) {
        let [cancel, confirm] = inside::<Button>(app, picker)[..] else {
            panic!("cancel and confirm");
        };
        (cancel, confirm)
    }

    fn selection(app: &App, picker: Handle<PickerSheet>) -> Vec<bool> {
        app.widget::<PickerSheet>(picker)
            .unwrap()
            .rows
            .iter()
            .map(|r| app.widget::<PickerRow>(*r).unwrap().selected)
            .collect()
    }

    #[test]
    fn confirming_a_tap_selects_and_confirm_picks_it() {
        let (mut app, win, picker) = setup_confirm();
        let open = open_with(&mut app, 3);
        emit(&mut app, picker, open);
        assert_eq!(
            selection(&app, picker),
            [true, false, false],
            "first by default"
        );

        let rows = app.widget::<PickerSheet>(picker).unwrap().rows.clone();
        let at = center(&app, rows[2]);
        touch_tap(&mut app, win, at);
        assert!(shown(&app, picker), "a tap only selects");
        assert!(app.resource::<Log>().selected.is_empty());
        assert_eq!(selection(&app, picker), [false, false, true]);
        assert_eq!(app.component::<Paint>(rows[0].id()), Some(&Paint::None));

        let (_, open) = footer_buttons(&app, picker);
        let at = center(&app, open);
        touch_tap(&mut app, win, at);
        assert!(!shown(&app, picker));
        assert_eq!(
            app.resource::<Log>().selected,
            vec![PickerSelected { tag: 3, index: 2 }]
        );
    }

    #[test]
    fn confirming_starts_on_the_selected_item_and_cancel_gives_up() {
        let (mut app, win, picker) = setup_confirm();
        let mut open = open_with(&mut app, 3);
        open.items[1].selected = true;
        emit(&mut app, picker, open);
        assert_eq!(selection(&app, picker), [false, true, false]);

        let (cancel, _) = footer_buttons(&app, picker);
        let at = center(&app, cancel);
        touch_tap(&mut app, win, at);
        assert!(!shown(&app, picker));
        assert!(app.resource::<Log>().selected.is_empty());
        assert_eq!(app.resource::<Log>().closed, vec![PickerClosed { tag: 3 }]);
    }

    #[test]
    fn confirming_with_nothing_to_pick_disables_confirm_and_clears_the_footer() {
        let (mut app, _, picker) = setup_confirm();
        let mut open = open_with(&mut app, 0);
        open.empty = Some("No installed app can open this".into());
        emit(&mut app, picker, open);
        let p = app.widget::<PickerSheet>(picker).unwrap();
        let disabled = |app: &App, button: NodeId| {
            let native = app.widget::<Button>(button).unwrap().native();
            let native = app
                .widget::<mecha_wayland::prelude::Button>(native)
                .unwrap();
            native.props.is_disabled()
        };
        let (_, confirm) = footer_buttons(&app, picker);
        assert!(disabled(&app, confirm));
        // The text ends 16px over the footer's rule (the rule, 8px, the
        // 44px buttons, 16px), with no rule of the list's left between.
        let (origin, _) = sheet_rel(&app, picker);
        let text = app.component::<ComputedLayout>(p.nodes.empty).unwrap();
        let rule = origin.y() + origin.height() - (1.0 + 8.0 + BUTTON_HEIGHT + 16.0);
        assert_eq!(rule - text.content().bottom(), 16.0);
        let (list_top, _) = p.nodes.confirm.unwrap();
        assert!(!shown(&app, list_top));

        let open = open_with(&mut app, 2);
        emit(&mut app, picker, open);
        let (_, confirm) = footer_buttons(&app, picker);
        assert!(!disabled(&app, confirm));
        let (list_top, _) = app
            .widget::<PickerSheet>(picker)
            .unwrap()
            .nodes
            .confirm
            .unwrap();
        assert!(shown(&app, list_top));
    }

    #[test]
    fn confirming_geometry() {
        let (mut app, _, picker) = setup_confirm();
        let open = open_with(&mut app, 5);
        emit(&mut app, picker, open);
        let p = app.widget::<PickerSheet>(picker).unwrap();
        let (origin, rel) = sheet_rel(&app, picker);
        // Five apps fill it: the sheet grows to the window's top, the list
        // scrolling the rest.
        assert_eq!((origin.y(), origin.height()), (0.0, 451.0));
        // The subject row at y80, its two lines centred in it at x56; 8px
        // clear of it the rule at y132, then the list's 8px, and the first
        // row at y141.
        assert_eq!(
            rel(&app, p.nodes.subject.row.id()),
            (0.0, 80.0, 393.0, 44.0)
        );
        let (label_x, label_y, _, _) = rel(&app, p.nodes.subject.label.id());
        assert_eq!((label_x, label_y), (56.0, 83.0));
        assert_eq!(rel(&app, p.nodes.subject.detail.id()).1, 103.0);
        assert_eq!(rel(&app, p.nodes.list.id()).1, 133.0);
        assert_eq!(rel(&app, p.rows[0].id()).1, 141.0);
        // The footer: its rule, 8px, two 44px buttons 12 apart at the 16px
        // margins, and 16px under them.
        let (cancel, open) = footer_buttons(&app, picker);
        let top = origin.height() - 60.0;
        let (cx, cy, cw, ch) = rel(&app, cancel);
        let (ox, oy, ow, oh) = rel(&app, open);
        assert_eq!((cx, cy, ch), (16.0, top, BUTTON_HEIGHT));
        assert_eq!((oy, oh), (top, BUTTON_HEIGHT));
        assert_eq!(ox - (cx + cw), 12.0, "12 apart");
        assert_eq!(ox + ow, 393.0 - 16.0, "16 from the right");
        assert!((cw - ow).abs() <= 1.0, "halves: {cw} {ow}");
    }

    fn send(app: &mut App, intent: NavIntent) {
        app.signal(intent);
        app.flush();
        app.tick();
    }

    #[test]
    fn keys_start_on_the_picked_row_and_back_cancels() {
        let (mut app, win, picker) = setup();
        app.resource_mut::<KeyboardWindow>().0 = Some(win);
        let open = |items| opening(3, "Session", items);
        let sessions = || {
            vec![
                PickerItem::new("Mechanix"),
                PickerItem::new("Sway").selected(true),
                PickerItem::new("Plasma"),
            ]
        };
        emit(&mut app, picker, open(sessions()));
        let p = app.widget::<PickerSheet>(picker).unwrap();
        let (cancel, rows) = (p.nodes.cancel.id(), p.rows.clone());
        let focused = |app: &App| app.resource::<NavFocus>().focused(win);
        assert_eq!(focused(&app), Some(rows[1].id()));
        let up = NavIntent::Move(NavDirection::Up);
        send(&mut app, up);
        send(&mut app, up);
        assert_eq!(focused(&app), Some(rows[0].id()));
        send(&mut app, up);
        assert_eq!(focused(&app), Some(cancel));
        send(&mut app, NavIntent::Move(NavDirection::Down));
        send(&mut app, NavIntent::Activate);
        assert!(!shown(&app, picker));
        let selected = PickerSelected { tag: 3, index: 0 };
        assert_eq!(app.resource::<Log>().selected, [selected]);

        emit(&mut app, picker, open(sessions()));
        send(&mut app, NavIntent::Back);
        assert!(!shown(&app, picker));
        assert_eq!(app.resource::<Log>().closed, [PickerClosed { tag: 3 }]);
        assert_eq!(app.resource::<Log>().dismissed, []);

        // Nothing to pick: ✕ is all there is.
        emit(&mut app, picker, open(Vec::new()));
        assert_eq!(focused(&app), Some(cancel));
    }

    #[test]
    fn confirming_by_key_selects_a_row_then_picks_it() {
        let (mut app, win, picker) = setup_confirm();
        app.resource_mut::<KeyboardWindow>().0 = Some(win);
        let open = open_with(&mut app, 3);
        emit(&mut app, picker, open);
        let rows = app.widget::<PickerSheet>(picker).unwrap().rows.clone();
        let (cancel, confirm) = footer_buttons(&app, picker);
        let focused = |app: &App| app.resource::<NavFocus>().focused(win);
        assert_eq!(focused(&app), Some(rows[0].id()));
        let to = NavIntent::Move;
        send(&mut app, to(NavDirection::Down)); // Only shows the focus.
        send(&mut app, NavIntent::Activate);
        assert_eq!(focused(&app), Some(confirm), "though it was selected");
        send(&mut app, to(NavDirection::Left));
        assert_eq!(focused(&app), Some(cancel));

        app.signal(FocusItem(rows[1].id()));
        app.tick();
        send(&mut app, NavIntent::Activate);
        assert!(shown(&app, picker), "only selected");
        assert_eq!(selection(&app, picker), [false, true, false]);
        assert_eq!(focused(&app), Some(confirm));
        send(&mut app, NavIntent::Activate);
        assert!(!shown(&app, picker));
        let selected = PickerSelected { tag: 3, index: 1 };
        assert_eq!(app.resource::<Log>().selected, [selected]);
    }
}
