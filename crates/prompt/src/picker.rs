//! Reusable in-window selection bottom sheet: a dimmed scrim, a bottom sheet
//! with `✕` and a title, and a vertical scrolling list of selectable rows.
//!
//! Spawn [`PickerSheetBuilder`] once as a child of a full-screen container.
//! Emit [`OpenPicker`] at it to populate and show the sheet, [`ClosePicker`]
//! to dismiss it programmatically, and handle [`PickerSelected`] /
//! [`PickerClosed`] on it. One sheet can serve several triggers via `tag`.
//!
//! Without a pointer, the focus starts on the picked row, and Back does what
//! ✕ does.

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, BottomSheetStyle, SheetClosed, Text, TextContextExt,
    TextOverflow, TextVariant, bottom_sheet, text,
};
use mecha_wayland::prelude::*;

use crate::sheet::{restyle, spawn_base};

/// Backdrop opacity behind the sheet, matching the shell's prompt scrim.
const SCRIM_OPACITY: f32 = 0.85;
/// Row touch height.
const ROW_HEIGHT: f32 = 56.0;
/// Leading item icon size: an app's icon, or a glyph, in a 24px box at the
/// row's left edge (16px margin, text at 48). A sprite loaded larger is
/// drawn downscaled, so hosts load them at at least this size.
const ROW_ICON: f32 = 24.0;
/// The trailing radio's slot, centred on the row's right edge: a 40px box
/// ending 20px from the sheet edge…
const RADIO_SLOT: f32 = 40.0;
/// …and the radio glyph inside it: a 24px SVG whose ring spans 20px.
const RADIO: f32 = 24.0;
/// Maximum share of the parent height the sheet takes before scrolling.
const MAX_HEIGHT: f32 = 75.0;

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
    /// Secondary row label, under the primary: what it is, or that it
    /// was used last.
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

/// Populate and show a [`PickerSheet`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPicker {
    /// Caller-chosen tag echoed back in [`PickerSelected`] and [`PickerClosed`].
    pub tag: u32,
    pub title: String,
    /// What is being picked from, under the title: the file or link, or
    /// what to select. `None` shows nothing there.
    pub subtitle: Option<String>,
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
struct RowPicked(usize);
impl Event for RowPicked {}

/// Builder for a reusable [`PickerSheet`] overlay.
#[derive(Debug, Clone, Copy)]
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
}

impl PickerSheetBuilder {
    pub fn new(close: SpriteId, radio_selected: SpriteId, radio_unselected: SpriteId) -> Self {
        Self {
            close,
            radio_selected,
            radio_unselected,
            dismissable: true,
        }
    }

    pub fn dismissable(mut self, dismissable: bool) -> Self {
        self.dismissable = dismissable;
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
    radio_selected: SpriteId,
    radio_unselected: SpriteId,
    sheet: Handle<BottomSheet>,
    cancel: Handle<Div>,
    title: Handle<Text>,
    subtitle: Handle<Text>,
    empty: Handle<Text>,
    list: Handle<Scrollable>,
    rows: Vec<Handle<PickerRow>>,
    tag: Option<u32>,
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
        let base = spawn_base(
            s,
            me,
            bottom_sheet()
                .style(sheet_style)
                .scrim(true)
                .dismissible(b.dismissable)
                .max_height(percent(MAX_HEIGHT)),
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
        // Below the header: 16px, then the subtitle (its one line), 12px,
        // then the list — the first row at y110, or y80 with nothing under
        // the title. The sheet ends 16px past the list.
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
        // The subtitle runs at the sheet's 16px margin, not under the title.
        let text_margin = LayoutStyle::default().padding(Insets::new(
            px(0.0),
            px(Spacing::Space200.dp()),
            px(0.0),
            px(Spacing::Space200.dp()),
        ));
        let subtitle = s.spawn(
            base.body,
            text("")
                .variant(TextVariant::BodyMedium)
                .color(ColorRole::OnSecondaryFixed)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis)
                .style(text_margin.clone().hidden()),
        );
        let empty = s.spawn(
            base.body,
            text("")
                .wrap(TextWrap::Word)
                .variant(TextVariant::BodyLarge)
                .color(ColorRole::OnSecondaryFixed)
                .style(text_margin.hidden()),
        );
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

        s.on::<OpenPicker>(me, open);
        s.on::<ClosePicker>(me, |ctx, _| dismiss(ctx));
        s.clickable(base.cancel, |ctx, _| dismiss(ctx));
        s.on::<SheetClosed>(base.sheet, |ctx, _| {
            // A sheet that cannot be dismissed never closes this way;
            // if one somehow does, put it back rather than give up.
            let (dismissable, sheet) = (ctx.me().dismissable, ctx.me().sheet);
            if dismissable {
                dismiss_gesture(ctx);
            } else if let Some(mut s) = ctx.at(sheet) {
                s.open();
            }
        });
        s.on::<RowPicked>(me, pick);

        PickerSheet {
            dismissable: b.dismissable,
            radio_selected: b.radio_selected,
            radio_unselected: b.radio_unselected,
            sheet: base.sheet,
            cancel: base.cancel,
            title: base.title,
            subtitle,
            empty,
            list,
            rows: Vec::new(),
            tag: None,
        }
    }
}

fn clear_rows(ctx: &mut Context<'_, PickerSheet>) {
    for row in std::mem::take(&mut ctx.me().rows) {
        ctx.remove(row);
    }
}

fn hide(ctx: &mut Context<'_, PickerSheet>) {
    clear_rows(ctx);
    let sheet = ctx.me().sheet;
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
    let (sheet, cancel, title, subtitle, empty, list, radio_selected, radio_unselected) = {
        let p = ctx.me();
        (
            p.sheet,
            p.cancel,
            p.title,
            p.subtitle,
            p.empty,
            p.list,
            p.radio_selected,
            p.radio_unselected,
        )
    };
    ctx.me().tag = Some(e.tag);

    if let Some(mut t) = ctx.at(title) {
        t.set_text(e.title.clone());
    }
    if let Some(mut t) = ctx.at(subtitle) {
        let shown = e.subtitle.as_deref().is_some_and(|s| !s.is_empty());
        t.set_display(if shown {
            Display::Flex
        } else {
            Display::Hidden
        });
        t.set_text(e.subtitle.clone().unwrap_or_default());
    }
    if let Some(mut t) = ctx.at(empty) {
        let shown = e.items.is_empty() && e.empty.is_some();
        t.set_display(if shown {
            Display::Flex
        } else {
            Display::Hidden
        });
        t.set_text(e.empty.clone().unwrap_or_default());
    }
    if let Some(mut l) = ctx.at(list) {
        l.reset_scroll();
        l.set_display(if e.items.is_empty() {
            Display::Hidden
        } else {
            Display::Block
        });
    }

    let rows: Vec<Handle<PickerRow>> = e
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            ctx.spawn(
                list,
                PickerRowBuilder {
                    sheet: me,
                    index,
                    item: item.clone(),
                    radio: if item.selected {
                        radio_selected
                    } else {
                        radio_unselected
                    },
                },
            )
        })
        .collect();
    // On the picked row, else the first; with none, on ✕.
    let picked = e.items.iter().position(|item| item.selected).unwrap_or(0);
    let start = rows.get(picked).map_or(cancel.id(), |row| row.id());
    ctx.signal(FocusItem(start));
    ctx.me().rows = rows;

    if let Some(mut s) = ctx.at(sheet) {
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

fn pick(ctx: &mut Context<'_, PickerSheet>, e: &RowPicked) {
    let Some(tag) = ctx.me().tag.take() else {
        return;
    };
    hide(ctx);
    let me = ctx.handle();
    ctx.emit(PickerSelected { tag, index: e.0 }, me);
}

/// A row's leading icon, by how it is tinted (see [`PickerIcon`]).
#[derive(Clone, Copy)]
enum Leading {
    Sprite(Handle<Icon>),
    Glyph(Handle<Icon>),
    Image(Handle<Image>),
}

struct PickerRow {
    sheet: Handle<PickerSheet>,
    index: usize,
    selected: bool,
    leading: Option<Leading>,
    radio: Handle<Icon>,
}

struct PickerRowBuilder {
    sheet: Handle<PickerSheet>,
    index: usize,
    item: PickerItem,
    radio: SpriteId,
}

impl Build for PickerRowBuilder {
    type Widget = PickerRow;
}

fn sync_row_theme(ctx: &mut Context<'_, PickerRow>) {
    let (selected, leading, radio) = {
        let r = ctx.me();
        (r.selected, r.leading, r.radio)
    };
    if selected {
        let bg = ctx.color(ColorRole::SurfaceContainerHigh);
        *ctx.component_mut::<Paint>().unwrap() = Paint::Quad(Quad::new(bg));
    }
    match leading {
        Some(Leading::Sprite(ic)) => {
            let color = ctx.color(if selected {
                ColorRole::OnSurface
            } else {
                ColorRole::OnSurfaceVariant
            });
            if let Some(mut h) = ctx.at(ic) {
                h.set_color(color);
            }
        }
        Some(Leading::Glyph(ic)) => {
            let color = ctx.color(ColorRole::OnSurfaceVariant);
            if let Some(mut h) = ctx.at(ic) {
                h.set_color(color);
            }
        }
        Some(Leading::Image(_)) | None => {}
    }
    let color = ctx.color(if selected {
        ColorRole::Primary
    } else {
        ColorRole::OnSurfaceVariant
    });
    if let Some(mut h) = ctx.at(radio) {
        h.set_color(color);
    }
}

impl Widget for PickerRow {
    type Builder = PickerRowBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        let selected = b.item.selected;
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .row()
            .align_items(Align::Center)
            .width(percent(100.0))
            .min_height(px(ROW_HEIGHT))
            .shrink(0.0)
            .column_gap(px(Spacing::Space100.dp()))
            .padding(Insets::new(
                px(Spacing::Space100.dp()),
                px(Spacing::Space250.dp()),
                px(Spacing::Space100.dp()),
                px(Spacing::Space200.dp()),
            ));
        if selected {
            *s.component_mut::<Paint>(me).unwrap() =
                Paint::Quad(Quad::new(s.color(ColorRole::SurfaceContainerHigh)));
        }

        let leading = b.item.icon.map(|which| match which {
            PickerIcon::Sprite(sprite) => Leading::Sprite(
                s.spawn(
                    me,
                    icon(sprite)
                        .size(Size::new(ROW_ICON, ROW_ICON))
                        .color(s.color(if selected {
                            ColorRole::OnSurface
                        } else {
                            ColorRole::OnSurfaceVariant
                        })),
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
            PickerIcon::Image(sprite) => Leading::Image(
                s.spawn(
                    me,
                    image(sprite).style(
                        LayoutStyle::default()
                            .size(px(ROW_ICON), px(ROW_ICON))
                            .shrink(0.0),
                    ),
                ),
            ),
        });

        let words = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .column()
                    .grow(1.0)
                    .shrink(1.0)
                    .min_width(px(0.0)),
            ),
        );
        s.spawn(
            words,
            text(b.item.label)
                .variant(TextVariant::BodyLarge)
                .color(ColorRole::OnSurface)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis),
        );
        if let Some(detail) = &b.item.detail {
            s.spawn(
                words,
                text(detail)
                    .variant(TextVariant::BodySmall)
                    .color(ColorRole::OnSecondaryFixed)
                    .max_lines(1)
                    .overflow(TextOverflow::Ellipsis),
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
            icon(b.radio)
                .size(Size::new(RADIO, RADIO))
                .color(s.color(if selected {
                    ColorRole::Primary
                } else {
                    ColorRole::OnSurfaceVariant
                })),
        );

        s.on_theme(me, sync_row_theme);
        s.clickable(me, |ctx, _| {
            let (sheet, index) = {
                let r = ctx.me();
                (r.sheet, r.index)
            };
            ctx.emit(RowPicked(index), sheet);
        });

        PickerRow {
            sheet: b.sheet,
            index: b.index,
            selected,
            leading,
            radio,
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
            let picker = s.spawn(
                me,
                PickerSheetBuilder::new(b.close, b.radio_selected, b.radio_unselected)
                    .dismissable(b.dismissable),
            );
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
        setup_with(true)
    }

    fn setup_with(dismissable: bool) -> (App, NodeId, Handle<PickerSheet>) {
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
        let icon = atlas
            .insert(
                Class::Icon,
                &Bitmap {
                    width: 1,
                    height: 1,
                    format: Format::R8,
                    pixels: vec![255],
                },
            )
            .unwrap();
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
            },
        );
        let picker = app.widget::<Host>(host).unwrap().picker;
        app.tick();
        (app, win, picker)
    }

    fn text_of(app: &App, h: Handle<WidgetText>) -> String {
        let native = app.widget::<WidgetText>(h).unwrap().native();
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

        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 7,
                title: "Session".into(),
                subtitle: None,
                empty: None,
                items: vec![
                    PickerItem::new("Mechanix").selected(true),
                    PickerItem::new("Sway"),
                ],
            },
        );
        assert!(shown(&app, picker));
        let p = app.widget::<PickerSheet>(picker).unwrap();
        assert_eq!(text_of(&app, p.title), "Session");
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
        let center = Point::new(b1.x() + b1.width() / 2.0, b1.y() + b1.height() / 2.0);
        touch_tap(&mut app, win, center);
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
        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 1,
                title: "Account".into(),
                subtitle: None,
                empty: None,
                items: vec![PickerItem::new("mecha")],
            },
        );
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
        let (mut app, win, picker) = setup_with(false);
        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 1,
                title: "Open with".into(),
                subtitle: None,
                empty: None,
                items: vec![PickerItem::new("Viewer")],
            },
        );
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
        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 1,
                title: "User".into(),
                subtitle: None,
                empty: None,
                items: vec![PickerItem::new("mecha")],
            },
        );
        // Switching to a different tag while open emits PickerClosed for tag 1.
        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 2,
                title: "Session".into(),
                subtitle: None,
                empty: None,
                items: vec![PickerItem::new("Mechanix")],
            },
        );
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
        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 1,
                title: "Session".into(),
                subtitle: None,
                empty: None,
                items: vec![PickerItem::new("Mechanix").selected(true)],
            },
        );
        let row = app.widget::<PickerSheet>(picker).unwrap().rows[0];
        let dark_bg = app.component::<Paint>(row).unwrap().clone();
        app.set_theme(MechanixTheme::light());
        app.flush();
        app.tick();
        let light_bg = app.component::<Paint>(row).unwrap().clone();
        assert_ne!(dark_bg, light_bg);
    }

    #[test]
    fn subtitle_detail_and_empty_show() {
        let (mut app, _, picker) = setup();
        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 1,
                title: "Open with".into(),
                subtitle: Some("photo.png".into()),
                empty: Some("No installed app can open this".into()),
                items: vec![PickerItem::new("Viewer").detail("Last used")],
            },
        );
        let p = app.widget::<PickerSheet>(picker).unwrap();
        assert_eq!(text_of(&app, p.subtitle), "photo.png");
        assert!(shown(&app, p.subtitle));
        assert!(!shown(&app, p.empty));
        // The detail line renders under the name.
        let row = p.rows[0];
        let texts: Vec<String> = {
            let inside: std::collections::HashSet<NodeId> = app.descendants(row).collect();
            let ids: Vec<NodeId> = app
                .widgets::<WidgetText>()
                .map(|(id, _)| id)
                .filter(|id| inside.contains(id))
                .collect();
            ids.iter()
                .map(|id| {
                    let w = app.widget::<WidgetText>(*id).unwrap();
                    let native = w.native();
                    app.widget::<NativeText>(native)
                        .unwrap()
                        .props
                        .string
                        .clone()
                })
                .collect()
        };
        assert!(texts.iter().any(|t| t == "Viewer"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Last used"), "{texts:?}");
        assert!(
            app.widget::<Icon>(app.widget::<PickerRow>(row).unwrap().radio)
                .is_some()
        );

        // No items: the empty text shows instead of the list.
        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 1,
                title: "Open with".into(),
                subtitle: None,
                empty: Some("No installed app can open this".into()),
                items: vec![],
            },
        );
        let p = app.widget::<PickerSheet>(picker).unwrap();
        assert!(!shown(&app, p.subtitle));
        assert!(shown(&app, p.empty));
        assert_eq!(text_of(&app, p.empty), "No installed app can open this");
        assert!(!shown(&app, p.list));
    }

    #[test]
    fn picker_geometry() {
        let (mut app, _, picker) = setup();
        let glyph = {
            let mut atlas = app.resource_mut::<Atlas>();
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
        };
        emit(
            &mut app,
            picker,
            OpenPicker {
                tag: 1,
                title: "Choose app".into(),
                subtitle: Some("Select an app.".into()),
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
        let surface = app.widget::<BottomSheet>(p.sheet).unwrap().surface();
        let header = app.widget::<BottomSheet>(p.sheet).unwrap().header();
        let origin = app.component::<ComputedLayout>(surface).unwrap().rect;
        let rel = |app: &App, n: NodeId| {
            let r = app.component::<ComputedLayout>(n).unwrap().rect;
            (
                r.x() - origin.x(),
                r.y() - origin.y(),
                r.width(),
                r.height(),
            )
        };
        let (rows, radio0, leading0) = {
            let rw = app.widget::<PickerRow>(p.rows[0]).unwrap();
            let leading = match rw.leading {
                Some(Leading::Sprite(h)) => Some(h.id()),
                _ => None,
            };
            (p.rows.clone(), rw.radio.id(), leading)
        };
        // The picker's geometry from the sheet's top: header row at y32
        // with the title at x56, the subtitle at y80, first row at y110,
        // rows 56 tall and adjacent, the icon box 24 at x16, row text at
        // x48, and the radio glyph box 24 at x341.
        let (_, header_y, _, header_h) = rel(&app, header.id());
        assert_eq!((header_y, header_h), (32.0, 32.0));
        assert_eq!(rel(&app, p.title.id()).0, 56.0);
        assert_eq!(rel(&app, p.subtitle.id()).1, 80.0);
        let (row0_x, row0_y, _, row0_h) = rel(&app, rows[0].id());
        assert_eq!((row0_x, row0_y, row0_h), (0.0, 110.0, ROW_HEIGHT));
        assert_eq!(rel(&app, rows[1].id()).1, 166.0);
        assert_eq!(rel(&app, radio0), (341.0, 126.0, RADIO, RADIO));
        assert_eq!(
            rel(&app, leading0.expect("the row's icon")),
            (16.0, 126.0, ROW_ICON, ROW_ICON)
        );
        let inside: std::collections::HashSet<NodeId> = app.descendants(rows[0]).collect();
        let text_ids: Vec<NodeId> = app
            .widgets::<WidgetText>()
            .map(|(id, _)| id)
            .filter(|id| inside.contains(id))
            .collect();
        assert!(!text_ids.is_empty());
        for id in text_ids {
            assert_eq!(rel(&app, id).0, 48.0, "row text at the text column");
        }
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
        let open = |items| OpenPicker {
            tag: 3,
            title: "Session".into(),
            subtitle: None,
            empty: None,
            items,
        };
        let sessions = || {
            vec![
                PickerItem::new("Mechanix"),
                PickerItem::new("Sway").selected(true),
                PickerItem::new("Plasma"),
            ]
        };
        emit(&mut app, picker, open(sessions()));
        let p = app.widget::<PickerSheet>(picker).unwrap();
        let (cancel, rows) = (p.cancel.id(), p.rows.clone());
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
}
