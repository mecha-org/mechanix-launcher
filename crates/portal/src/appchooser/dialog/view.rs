//! The sheet's widget: ✕ and "Open with" over one row per choice,
//! drawn from the [`Dialog`](super::Dialog)'s state.

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, FontWeight, SheetClosed, Text, TextOverflow, TextVariant,
    VerticalTrim, bottom_sheet, text,
};
use mecha_wayland::prelude::*;

use super::super::ChooserAnswered;
use super::{Dialog, HEADER_ICON, Icons, Refresh};

/// The backdrop over the screen around the sheet: Surface Container
/// Lowest, the status bar faint through it.
const BACKDROP_OPACITY: f32 = 0.85;
const TAP: f32 = 48.0;
/// The header's side padding: ✕ (48), then the title.
const HEADER_SIDE: f32 = 8.0;
const ROW_HEIGHT: f32 = 56.0;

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
    pub(super) list: Handle<Div>,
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

        let sheet = s.spawn(me, bottom_sheet());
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
            style.padding(Insets::new(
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
        let list = s.spawn(
            body,
            div().style(LayoutStyle::default().column().width(percent(100.0))),
        );

        s.on::<Clicked>(cancel, |ctx, _| answer(ctx, None));
        s.on::<SheetClosed>(sheet, |ctx, _| answer(ctx, None));
        s.on::<Refresh>(me, show);

        ChooserSheet {
            parts: Parts {
                sheet,
                cancel,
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

/// Redraw the rows from the chooser shown, and open the sheet if one is.
fn show(ctx: Ctx, _: &Refresh) {
    let choices = ctx
        .resource::<Dialog>()
        .shown
        .as_ref()
        .map(|c| c.choices.clone());
    for row in std::mem::take(&mut ctx.me().rows) {
        ctx.remove(row);
    }
    let Some(choices) = choices else {
        return;
    };
    let list = ctx.me().parts.list;
    let rows = choices
        .into_iter()
        .map(|id| ctx.spawn(list, ChoiceRowBuilder { id }))
        .collect();
    ctx.me().rows = rows;
    // Back up, if the user dragged it away last time.
    let sheet = ctx.me().parts.sheet;
    if let Some(mut sheet) = ctx.at(sheet) {
        sheet.open();
    }
}

/// One choice: tapping it answers with its desktop ID.
pub(super) struct ChoiceRow {
    pub(super) id: String,
    // Read by the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) label: Handle<Text>,
}

pub(super) struct ChoiceRowBuilder {
    id: String,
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
            .width(percent(100.0))
            .min_height(px(ROW_HEIGHT))
            .padding(Insets::new(
                px(0.0),
                px(Spacing::Space200.dp()),
                px(0.0),
                px(Spacing::Space200.dp()),
            ));
        let label = s.spawn(
            me,
            text(b.id.clone())
                .variant(TextVariant::BodyLarge)
                .color(ColorRole::OnSurface)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis),
        );
        s.on::<Clicked>(me, |ctx, _| {
            let choice = ctx.me().id.clone();
            answer(ctx, Some(choice));
        });
        ChoiceRow { id: b.id, label }
    }
}
