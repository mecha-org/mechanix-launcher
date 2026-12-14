//! The field for an answer that isn't a PIN: a bare line of text over an
//! underline, and at its right end a button that shows or hides a secret
//! as typed. Return answers. The view says what it shows with
//! [`FieldState`]; whether the secret is revealed is the field's own.

use mecha_wayland::mechanix_widgets::prelude::{FontContextExt, FontWeight};
use mecha_wayland::prelude::*;

use super::Icons;
use crate::unlock::UserInput;

/// The widest the field gets.
const FIELD_W: f32 = 476.0;
const FIELD_H: f32 = 44.0;
const FIELD_TEXT: u16 = 16;

/// What the field shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct FieldState {
    /// It takes the answer.
    pub shown: bool,
    /// It takes typing: shown, and no answer out.
    pub typing: bool,
    /// The answer is masked unless revealed.
    pub secret: bool,
    /// The line under it is an error.
    pub error: bool,
    /// Its answer was checked: empty it.
    pub clear: bool,
}
impl Event for FieldState {}

pub(super) struct FieldBuilder;
impl Build for FieldBuilder {
    type Widget = Field;
}

/// The field and its underline, one column.
pub(super) struct Field {
    pub(super) input: Handle<Input>,
    /// Shows or hides the text: there while the answer is secret.
    reveal: Handle<Div>,
    eye: Handle<Icon>,
    underline: Handle<Div>,
    state: FieldState,
    /// The secret shows as typed, until the field next hides or clears.
    pub(super) revealed: bool,
}

impl Widget for Field {
    type Builder = FieldBuilder;

    /// The field, hidden. Return answers with what it holds. Focused, it
    /// raises the on-screen keyboard as any field does.
    fn build(_: FieldBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .column()
            .width(percent(100.0))
            .max_width(px(FIELD_W))
            .shrink(0.0)
            .hidden();
        // The text with the eye over its right end.
        let field = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .relative()
                    .width(percent(100.0))
                    .height(px(FIELD_H)),
            ),
        );
        let font = s.font(FontWeight::Regular);
        // `style` is the field's inner box. Its text never runs under the
        // eye.
        let box_style = LayoutStyle::default()
            .row()
            .align_items(Align::Center)
            .size(percent(100.0), px(FIELD_H))
            .padding(Insets::new(px(0.0), px(FIELD_H), px(0.0), px(8.0)));
        let builder = input(font)
            .size(FIELD_TEXT)
            .color(s.color(ColorRole::OnSurface))
            .caret(s.color(ColorRole::Primary))
            .background(Color::TRANSPARENT)
            .border(0.0, Color::TRANSPARENT)
            .content_hint(ContentHint::HIDDENTEXT | ContentHint::SENSITIVEDATA)
            .content_purpose(ContentPurpose::Password)
            .style(box_style);
        let input = s.spawn(field, builder);
        *s.component_mut::<LayoutStyle>(input).unwrap() =
            LayoutStyle::default().width(percent(100.0));
        // Over the field's right end, so a press on it is the field's too,
        // and keeps its focus.
        let reveal = s.spawn(
            field,
            div().style(
                LayoutStyle::default()
                    .absolute()
                    .inset(Insets::new(px(0.0), px(0.0), px(0.0), auto()))
                    .width(px(FIELD_H))
                    .center(),
            ),
        );
        let show = s.resource::<Icons>().show;
        let eye = s.spawn(
            reveal,
            icon(show).color(s.color(ColorRole::OnSurfaceVariant)),
        );
        let underline = s.spawn(
            me,
            div().style(LayoutStyle::default().width(percent(100.0)).height(px(1.0))),
        );
        // It keeps the text, disabled, while its answer is checked; the
        // view empties it after.
        s.on::<InputSubmit>(input, move |ctx, _| {
            let answer = ctx
                .widget::<Input>(input.id())
                .filter(|i| !i.is_disabled())
                .map(Input::secret);
            if let Some(answer) = answer {
                ctx.signal(UserInput::Answer(answer));
            }
        });
        // Typing (on-screen or hardware keys) clears "Incorrect password".
        s.on::<InputEdit>(input, |ctx, e| {
            if e.commit.as_ref().is_some_and(|c| !c.is_empty()) || e.delete_before > 0 {
                ctx.signal(UserInput::Typed);
            }
        });
        s.on::<KeyPress>(input, |ctx, e| {
            if matches!(e.meaning, KeyMeaning::Text(_) | KeyMeaning::Backspace) {
                ctx.signal(UserInput::Typed);
            }
        });
        s.on::<Clicked>(reveal, |ctx, _| {
            ctx.me().revealed ^= true;
            sync(ctx);
        });
        s.on::<FieldState>(me, |ctx, state| {
            let was_shown = ctx.me().state.shown;
            ctx.me().state = *state;
            // Emptied and masked again as it goes.
            let gone = was_shown && !state.shown;
            if gone || state.clear {
                ctx.me().revealed = false;
            }
            if gone || state.clear {
                let input = ctx.me().input;
                InputContext::set_text(&mut ctx.at(input).unwrap(), "");
            }
            sync(ctx);
        });
        Field {
            input,
            reveal,
            eye,
            underline,
            state: FieldState::default(),
            revealed: false,
        }
    }
}

/// Shown while it takes the answer, disabled while the answer is out or
/// a wait runs; a secret masked unless revealed, with the button to
/// switch. The underline is in the accent, red after an error, dim while
/// disabled.
fn sync(ctx: &mut Context<'_, Field>) {
    let (f, revealed) = {
        let f = ctx.me();
        (f.state, f.revealed)
    };
    let (input, reveal, eye, underline) = {
        let me = ctx.me();
        (me.input, me.reveal, me.eye, me.underline)
    };
    let icons = *ctx.resource::<Icons>();
    ctx.set_display(if f.shown {
        Display::Flex
    } else {
        Display::Hidden
    });
    {
        let mut input = ctx.at(input).unwrap();
        input.set_hidden(f.secret && !revealed);
        InputContext::set_disabled(&mut input, f.shown && !f.typing);
    }
    ctx.at(reveal)
        .unwrap()
        .set_display(if f.secret && f.typing {
            Display::Flex
        } else {
            Display::Hidden
        });
    IconContext::set_sprite(
        &mut ctx.at(eye).unwrap(),
        if revealed { icons.hide } else { icons.show },
    );
    let line = ctx.color(if !f.typing {
        ColorRole::OutlineVariant
    } else if f.error {
        ColorRole::Error
    } else {
        ColorRole::Primary
    });
    ctx.at(underline)
        .unwrap()
        .set_paint(Paint::Quad(Quad::new(line)));
}
