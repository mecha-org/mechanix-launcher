//! A yes-or-no question: a bottom sheet with ✕, the title and ✓ in its
//! header, and a message under them, over a backdrop that dims the screen.
//! For a prompt that asks nothing to be typed or chosen, only whether to
//! go ahead.
//!
//! [`Ask`] sets what it asks and opens the sheet; ✓ answers yes, and ✕ or
//! dragging the sheet down answers no. Either way [`Answered`] goes out,
//! with the owner the question was built for.

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, FontWeight, SheetClosed, Text, TextContextExt,
    TextOverflow, TextVariant, VerticalTrim, bottom_sheet, text,
};
use mecha_wayland::prelude::*;

use crate::Owner;

/// The backdrop over the screen around the sheet: Surface Container
/// Lowest, what is under it faint through it.
const BACKDROP_OPACITY: f32 = 0.85;
/// The header's icons (✕, ✓) and their tap area.
pub const HEADER_ICON: u32 = 20;
const TAP: f32 = 48.0;
const OK_CIRCLE: f32 = 32.0;
/// The header's side padding: ✕ (48), the title, ✓ (48), no gaps.
const HEADER_SIDE: f32 = 8.0;

/// `owner`'s question was answered: `yes` for ✓.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answered {
    pub owner: Owner,
    pub yes: bool,
}
impl Signal for Answered {}

/// Ask this, and open the sheet.
pub struct Ask {
    pub title: String,
    pub message: String,
}
impl Event for Ask {}

pub struct QuestionBuilder {
    pub owner: Owner,
    /// ✕ and ✓, [`HEADER_ICON`] pixels high.
    pub close: SpriteId,
    pub confirm: SpriteId,
}

impl Build for QuestionBuilder {
    type Widget = Question;
}

pub struct Question {
    owner: Owner,
    pub parts: Parts,
}

#[derive(Clone, Copy)]
pub struct Parts {
    pub sheet: Handle<BottomSheet>,
    pub cancel: Handle<Div>,
    pub ok: Handle<Div>,
    pub title: Handle<Text>,
    pub message: Handle<Text>,
}

type Spawn<'a, 'b> = &'a mut Spawner<'b, Question>;

/// Replace `node`'s layout with `change` of it.
fn restyle(s: Spawn, node: impl Into<NodeId>, change: impl FnOnce(LayoutStyle) -> LayoutStyle) {
    let mut style = s.component_mut::<LayoutStyle>(node).unwrap();
    let changed = change(style.clone());
    *style = changed;
}

fn tap_area() -> LayoutStyle {
    LayoutStyle::default()
        .size(px(TAP), px(TAP))
        .shrink(0.0)
        .center()
}

impl Widget for Question {
    type Builder = QuestionBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .absolute()
            .inset(Insets::all(px(0.0)))
            .size(percent(100.0), percent(100.0));
        let backdrop = s
            .color(ColorRole::SurfaceContainerLowest)
            .with_alpha(BACKDROP_OPACITY);
        *s.component_mut::<Paint>(me).unwrap() = Paint::Quad(Quad::new(backdrop));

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
                px(Spacing::Space300.dp()),
                px(Spacing::Space300.dp()),
                // Under the title, lined up with it.
                px(HEADER_SIDE + TAP),
            ))
        });

        let header_icon = Size::new(HEADER_ICON as f32, HEADER_ICON as f32);
        let cancel = s.spawn(header, div().style(tap_area()));
        s.spawn(
            cancel,
            icon(b.close)
                .size(header_icon)
                .color(s.color(ColorRole::OnSurface)),
        );
        let title_large = s.typography(TextVariant::TitleLarge);
        let title = s.spawn(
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
                .style(LayoutStyle::default().margin(Insets::new(
                    px(0.0),
                    auto(),
                    px(0.0),
                    px(0.0),
                ))),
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
            icon(b.confirm)
                .size(header_icon)
                .color(s.color(ColorRole::OnSurface)),
        );
        let message = s.spawn(
            body,
            text("")
                .wrap(TextWrap::Word)
                .variant(TextVariant::BodyLarge)
                .color(ColorRole::OnSurfaceVariant),
        );

        s.on::<Clicked>(cancel, |ctx, _| answer(ctx, false));
        s.on::<Clicked>(ok, |ctx, _| answer(ctx, true));
        s.on::<SheetClosed>(sheet, |ctx, _| answer(ctx, false));
        s.on::<Ask>(me, |ctx, e| {
            let p = ctx.me().parts;
            if let Some(mut t) = ctx.at(p.title) {
                t.set_text(e.title.clone());
            }
            if let Some(mut t) = ctx.at(p.message) {
                t.set_text(e.message.clone());
            }
            // Back up, if the user dragged it away last time.
            if let Some(mut sheet) = ctx.at(p.sheet) {
                sheet.open();
            }
        });

        Question {
            owner: b.owner,
            parts: Parts {
                sheet,
                cancel,
                ok,
                title,
                message,
            },
        }
    }
}

fn answer(ctx: &mut Context<'_, Question>, yes: bool) {
    let owner = ctx.me().owner;
    ctx.signal(Answered { owner, yes });
}
