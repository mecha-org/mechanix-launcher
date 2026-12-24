//! A yes-or-no question: a bottom sheet with ✕, the title and ✓ in its
//! header, and a message under them, over the prompt's scrim.
//! For a prompt that asks nothing to be typed or chosen, only whether to
//! go ahead.
//!
//! [`Ask`] sets what it asks and opens the sheet; ✓ answers yes, and ✕
//! answers no, as [`Answered`]. A prompt built to give up that way (see
//! [`crate::spawn`]) also gives up on a tap on the scrim or a drag of
//! the sheet down — as the separate [`Dismissed`], which the owner
//! handles as it likes (answering no is the usual default). A question
//! is not dismissable by being a question: that is the owner's call at
//! spawn, and a `Dismissed` nobody handles leaves the sheet down with
//! the turn still held.
//!
//! Without a pointer, the focus starts on ✕, the answer that changes
//! nothing, and Back answers no.

use mecha_wayland::mechanix_widgets::prelude::{
    BottomSheet, BottomSheetContextExt, SheetClosed, Text, TextContextExt, TextVariant, text,
};
use mecha_wayland::prelude::*;

use crate::Owner;
use crate::sheet::{self, HEADER_SIDE, SheetOptions, TAP};

/// The header's icons (✕, ✓), re-exported from [`sheet`].
pub const HEADER_ICON: u32 = sheet::HEADER_ICON;

/// `owner`'s question was answered: `yes` for ✓.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answered {
    pub owner: Owner,
    pub yes: bool,
}
impl Signal for Answered {}

/// The user gave the question up without answering: a tap on the scrim,
/// or dragging the sheet down, on a prompt built dismissable. Distinct
/// from ✕'s answered-no, so an owner may handle it separately; the
/// usual default is to treat it as no. The owner must handle it —
/// ignored, the sheet stays down and the turn stays held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dismissed {
    pub owner: Owner,
}
impl Signal for Dismissed {}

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

impl Widget for Question {
    type Builder = QuestionBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        let chrome = sheet::spawn(
            s,
            me,
            SheetOptions::compact("", b.close, b.confirm)
                // Under the title, lined up with it.
                .body_left(HEADER_SIDE + TAP),
        );
        let message = s.spawn(
            chrome.body,
            text("")
                .wrap(TextWrap::Word)
                .variant(TextVariant::BodyLarge)
                .color(ColorRole::OnSurfaceVariant),
        );

        for button in [chrome.cancel, chrome.ok] {
            *s.component_mut::<NavItem>(button).unwrap() = NavItem(true);
        }
        s.on::<NavBack>(me, |ctx, _| answer(ctx, false));
        s.on::<Clicked>(chrome.cancel, |ctx, _| answer(ctx, false));
        s.on::<Clicked>(chrome.ok, |ctx, _| answer(ctx, true));
        // On the sheet, which takes taps outside its surface too.
        s.on::<Clicked>(chrome.sheet, on_scrim_tap);
        s.on::<SheetClosed>(chrome.sheet, on_sheet_closed);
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
            // Not where the last question was answered.
            ctx.signal(FocusItem(p.cancel.id()));
        });

        Question {
            owner: b.owner,
            parts: Parts {
                sheet: chrome.sheet,
                cancel: chrome.cancel,
                ok: chrome.ok,
                title: chrome.title,
                message,
            },
        }
    }
}

fn answer(ctx: &mut Context<'_, Question>, yes: bool) {
    let owner = ctx.me().owner;
    ctx.signal(Answered { owner, yes });
}

/// A tap on the scrim — in the window but outside the sheet — dismisses,
/// but only for a prompt that gives up that way (see [`crate::spawn`]);
/// the sheet's own taps never reach here as scrim.
fn on_scrim_tap(ctx: &mut Context<'_, Question>, e: &Clicked) {
    let (owner, sheet) = (ctx.me().owner, ctx.me().parts.sheet);
    let shown_dismissable = {
        let q = ctx.resource::<crate::PromptQueue>();
        q.shown == Some(owner) && q.dismissables.get(&owner).copied().unwrap_or(false)
    };
    if !shown_dismissable {
        return;
    }
    let surface = ctx.at(sheet).map(|mut s| s.me().surface());
    let outside = surface
        .and_then(|surface| {
            ctx.at(surface)
                .and_then(|c| c.component::<ComputedLayout>().map(|l| l.rect))
        })
        .is_some_and(|rect| !rect.contains(e.position));
    if outside {
        dismiss(ctx);
    }
}

/// Dragging the sheet down dismisses, for a prompt that gives up that
/// way; otherwise the sheet goes back up.
fn on_sheet_closed(ctx: &mut Context<'_, Question>, _: &SheetClosed) {
    let (owner, sheet) = (ctx.me().owner, ctx.me().parts.sheet);
    let dismissable = ctx
        .resource::<crate::PromptQueue>()
        .dismissables
        .get(&owner)
        .copied()
        .unwrap_or(false);
    if dismissable {
        dismiss(ctx);
    } else if let Some(mut s) = ctx.at(sheet) {
        s.open();
    }
}

fn dismiss(ctx: &mut Context<'_, Question>) {
    let owner = ctx.me().owner;
    ctx.signal(Dismissed { owner });
}
