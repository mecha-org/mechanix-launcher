//! The sheet's widget: ✕ and "Open with", the file or link under them,
//! and a scrolling list of one row per choice, drawn from the
//! [`Dialog`](super::Dialog)'s state.

use apps::RowIcon;
use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, FontWeight, SheetClosed, Text, TextContextExt,
    TextOverflow, TextVariant, VerticalTrim, bottom_sheet, text,
};
use mecha_wayland::prelude::*;

use super::super::ChooserAnswered;
use super::choices::Choice;
use super::{Dialog, HEADER_ICON, Icons, Refresh};

/// The backdrop over the screen around the sheet: Surface Container
/// Lowest, the status bar faint through it.
const BACKDROP_OPACITY: f32 = 0.85;
const TAP: f32 = 48.0;
/// The header's side padding: ✕ (48), then the title.
const HEADER_SIDE: f32 = 8.0;
const ROW_HEIGHT: f32 = 56.0;
const APP_ICON: f32 = 40.0;
/// The most of the screen the sheet takes; a longer list scrolls.
const SHEET_MAX: f32 = 75.0;

const EMPTY: &str = "No installed app can open this";

pub(super) struct ChooserSheet {
    pub(super) parts: Parts,
    /// One per choice of the chooser shown, in its order.
    pub(super) rows: Vec<Handle<ChoiceRow>>,
}

#[derive(Clone, Copy)]
pub(super) struct Parts {
    pub(super) sheet: Handle<BottomSheet>,
    // Read by the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) cancel: Handle<Div>,
    /// The file or link being opened.
    pub(super) target: Handle<Text>,
    /// Said when there are no choices.
    pub(super) empty: Handle<Text>,
    pub(super) list: Handle<Scrollable>,
}

pub(super) struct ChooserSheetBuilder;

impl Build for ChooserSheetBuilder {
    type Widget = ChooserSheet;
}

type Spawn<'a, 'b> = &'a mut Spawner<'b, ChooserSheet>;
type Ctx<'a, 'b> = &'a mut Context<'b, ChooserSheet>;

/// Replace `node`'s layout with `change` of it.
fn restyle(s: Spawn, node: impl Into<NodeId>, change: impl FnOnce(LayoutStyle) -> LayoutStyle) {
    let mut style = s.component_mut::<LayoutStyle>(node).unwrap();
    let changed = change(style.clone());
    *style = changed;
}

impl Widget for ChooserSheet {
    type Builder = ChooserSheetBuilder;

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

        let sheet = s.spawn(me, bottom_sheet().max_height(percent(SHEET_MAX)));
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
        restyle(s, body, |style| {
            style
                // Within the sheet's height: the list scrolls.
                .shrink(1.0)
                .min_height(px(0.0))
                .row_gap(px(Spacing::Space100.dp()))
                .padding(Insets::new(
                    px(0.0),
                    px(0.0),
                    px(Spacing::Space300.dp()),
                    px(0.0),
                ))
        });

        let cancel = s.spawn(
            header,
            div().style(
                LayoutStyle::default()
                    .size(px(TAP), px(TAP))
                    .shrink(0.0)
                    .center(),
            ),
        );
        s.spawn(
            cancel,
            icon(icons.close)
                .size(Size::new(HEADER_ICON, HEADER_ICON))
                .color(s.color(ColorRole::OnSurface)),
        );
        let title_large = s.typography(TextVariant::TitleLarge);
        s.spawn(
            header,
            text("Open with")
                .variant(TextVariant::TitleLarge)
                .weight(FontWeight::Regular)
                .line_height(title_large.line_height)
                .letter_spacing(title_large.letter_spacing)
                .vertical_trim(VerticalTrim::CapHeight)
                .color(ColorRole::OnSurface)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis),
        );
        // Under the title, lined up with it.
        let under_title = Insets::new(
            px(0.0),
            px(Spacing::Space300.dp()),
            px(0.0),
            px(HEADER_SIDE + TAP),
        );
        let target = s.spawn(
            body,
            text("")
                .variant(TextVariant::BodyMedium)
                .color(ColorRole::OnSurfaceVariant)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis)
                .style(LayoutStyle::default().padding(under_title).hidden()),
        );
        let empty = s.spawn(
            body,
            text(EMPTY)
                .wrap(TextWrap::Word)
                .variant(TextVariant::BodyLarge)
                .color(ColorRole::OnSurfaceVariant)
                .style(LayoutStyle::default().padding(under_title).hidden()),
        );
        let list = s.spawn(
            body,
            scrollable().style(
                LayoutStyle::default()
                    .block()
                    .width(percent(100.0))
                    .shrink(1.0)
                    .min_height(px(0.0)),
            ),
        );

        s.on::<Clicked>(cancel, |ctx, _| answer(ctx, None));
        s.on::<SheetClosed>(sheet, |ctx, _| answer(ctx, None));
        s.on::<Refresh>(me, show);

        ChooserSheet {
            parts: Parts {
                sheet,
                cancel,
                target,
                empty,
                list,
            },
            rows: Vec::new(),
        }
    }
}

/// Answer the chooser shown with `choice`, or `None` to cancel.
fn answer<W: Widget>(ctx: &mut Context<'_, W>, choice: Option<String>) {
    let Some(handle) = ctx
        .resource::<Dialog>()
        .shown
        .as_ref()
        .map(|c| c.handle.clone())
    else {
        return;
    };
    ctx.signal(ChooserAnswered { handle, choice });
}

fn display(shown: bool) -> Display {
    if shown {
        Display::Flex
    } else {
        Display::Hidden
    }
}

/// Redraw from the chooser shown, and open the sheet if one is.
fn show(ctx: Ctx, _: &Refresh) {
    let (shown, target, rows) = {
        let dialog = ctx.resource::<Dialog>();
        let shown = dialog.shown.as_ref();
        (
            shown.is_some(),
            shown.and_then(|c| c.target.clone()),
            dialog.rows.clone(),
        )
    };
    for row in std::mem::take(&mut ctx.me().rows) {
        ctx.remove(row);
    }
    let p = ctx.me().parts;
    if let Some(mut t) = ctx.at(p.target) {
        t.set_display(display(target.is_some()));
        t.set_text(target.unwrap_or_default());
    }
    if let Some(mut t) = ctx.at(p.empty) {
        t.set_display(display(shown && rows.is_empty()));
    }
    if !shown {
        return;
    }
    let rows = rows
        .into_iter()
        .map(|(choice, icon)| ctx.spawn(p.list, ChoiceRowBuilder { choice, icon }))
        .collect();
    ctx.me().rows = rows;
    // Back up, if the user dragged it away last time.
    let sheet = ctx.me().parts.sheet;
    if let Some(mut sheet) = ctx.at(sheet) {
        sheet.open();
    }
}

/// One choice: its icon, name, and whether it was used last. Tapping it
/// answers with its desktop ID.
pub(super) struct ChoiceRow {
    pub(super) id: String,
    // Read by the tests, from here down.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) icon: RowIcon,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) name: Handle<Text>,
    /// "Last used", for the app chosen last time.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) last_used: Option<Handle<Text>>,
}

pub(super) struct ChoiceRowBuilder {
    choice: Choice,
    icon: RowIcon,
}

impl Build for ChoiceRowBuilder {
    type Widget = ChoiceRow;
}

impl Widget for ChoiceRow {
    type Builder = ChoiceRowBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .row()
            .align_items(Align::Center)
            .gap(px(Spacing::Space200.dp()))
            .width(percent(100.0))
            .min_height(px(ROW_HEIGHT))
            .padding(Insets::new(
                px(Spacing::Space100.dp()),
                px(Spacing::Space300.dp()),
                px(Spacing::Space100.dp()),
                px(Spacing::Space300.dp()),
            ));
        b.icon.spawn(s, me, APP_ICON);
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
        let name = s.spawn(
            words,
            text(b.choice.name)
                .variant(TextVariant::BodyLarge)
                .color(ColorRole::OnSurface)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis),
        );
        let last_used = b.choice.last_used.then(|| {
            s.spawn(
                words,
                text("Last used")
                    .variant(TextVariant::BodySmall)
                    .color(ColorRole::OnSurfaceVariant)
                    .max_lines(1),
            )
        });
        s.on::<Clicked>(me, |ctx, _| {
            let choice = ctx.me().id.clone();
            answer(ctx, Some(choice));
        });
        ChoiceRow {
            id: b.choice.id,
            icon: b.icon,
            name,
            last_used,
        }
    }
}
