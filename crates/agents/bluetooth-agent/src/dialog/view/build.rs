//! Spawning the dialog's parts under the shared sheet: the device, the
//! code, and the answer fields. Each starts hidden or empty;
//! [`super::update`] fills them in.

use ::prompt::sheet::TAP;
use mecha_wayland::mechanix_widgets::prelude::{
    FontContextExt, FontWeight, Text, TextOverflow, TextVariant, text,
};
use mecha_wayland::prelude::*;

use super::super::Icons;
use super::{Field, Spawn};

const FIELD_HEIGHT: f32 = 40.0;
const AVATAR: f32 = 32.0;
const STROKE: f32 = 1.0;

/// The device's avatar beside its name and address.
pub(super) fn build_device(
    s: Spawn,
    body: NodeId,
    icons: Icons,
) -> (Handle<Icon>, Handle<Text>, Handle<Text>) {
    let row = s.spawn(
        body,
        div().style(
            LayoutStyle::default()
                .row()
                .align_items(Align::Center)
                .gap(px(Spacing::Space200.dp()))
                // With the body's gap, 24 dp above the message.
                .margin(Insets::new(
                    px(0.0),
                    px(0.0),
                    px(Spacing::Space150.dp()),
                    px(0.0),
                )),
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
    let circle = avatar;
    let avatar = s.spawn(
        avatar,
        icon(icons.bluetooth).color(s.color(ColorRole::Primary)),
    );
    s.on_theme(circle, move |ctx| {
        let (fill, fg) = (
            ctx.color(ColorRole::SurfaceContainerHighest),
            ctx.color(ColorRole::Primary),
        );
        if let Some(mut c) = ctx.at(circle) {
            c.set_background(fill);
        }
        if let Some(mut i) = ctx.at(avatar) {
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

/// The code, centred and large, and the keys typed of it.
pub(super) fn build_code(s: Spawn, body: NodeId) -> (Handle<Div>, Handle<Text>, Handle<Text>) {
    let code_box = s.spawn(
        body,
        div().style(
            LayoutStyle::default()
                .column()
                .width(percent(100.0))
                .align_items(Align::Center)
                .gap(px(Spacing::Space100.dp()))
                .hidden(),
        ),
    );
    let code = s.spawn(
        code_box,
        text("")
            .variant(TextVariant::DisplaySmall)
            .color(ColorRole::OnSurface)
            .max_lines(1),
    );
    let progress = s.spawn(
        code_box,
        text("")
            .variant(TextVariant::BodySmall)
            .color(ColorRole::OnSurfaceVariant)
            .max_lines(1),
    );
    (code_box, code, progress)
}

pub(super) fn build_field(
    s: Spawn,
    body: NodeId,
    icons: Icons,
    purpose: ContentPurpose,
    hint: &str,
) -> Field {
    let root = s.spawn(
        body,
        div().style(
            LayoutStyle::default()
                .column()
                .width(percent(100.0))
                .hidden(),
        ),
    );
    let field = s.spawn(
        root,
        div().style(LayoutStyle::default().relative().width(percent(100.0))),
    );
    let inset = px(Spacing::Space200.dp());
    let end_room = px(TAP);
    let font = s.font(FontWeight::Regular);
    // As the placeholder over it.
    let text_size = s.typography(TextVariant::BodyLarge).font_size.round() as u16;
    let input = s.spawn(
        field,
        input(font)
            .size(text_size)
            .color(s.color(ColorRole::OnSurface))
            .caret(s.color(ColorRole::Primary))
            .background(Color::TRANSPARENT)
            .border(0.0, Color::TRANSPARENT)
            // A pairing secret: kept out of the on-screen keyboard's
            // learning and suggestions.
            .content_hint(ContentHint::SENSITIVEDATA)
            .content_purpose(purpose)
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
        text(hint)
            .variant(TextVariant::BodyLarge)
            .color(ColorRole::OnSurfaceVariant)
            .max_lines(1)
            .overflow(TextOverflow::Ellipsis),
    );
    let alert = s.spawn(
        field,
        div().style(
            LayoutStyle::default()
                .absolute()
                .inset(Insets::new(px(0.0), px(0.0), px(0.0), auto()))
                .width(end_room)
                .center()
                .hidden(),
        ),
    );
    let warning = s.spawn(alert, icon(icons.warning).color(s.color(ColorRole::Error)));
    // The caret's and the underline's colours are the answer's: they tell
    // focus and errors apart.
    s.on_theme(root, move |ctx| {
        let (text, error) = (ctx.color(ColorRole::OnSurface), ctx.color(ColorRole::Error));
        if let Some(mut i) = ctx.at(input) {
            i.set_color(text);
        }
        if let Some(mut i) = ctx.at(warning) {
            i.set_color(error);
        }
    });
    let line = s.spawn(
        root,
        div()
            .style(LayoutStyle::default().size(percent(100.0), px(STROKE)))
            .background(s.color(ColorRole::Primary)),
    );
    let note = s.spawn(
        root,
        text("")
            .variant(TextVariant::BodySmall)
            .color(ColorRole::Error)
            .style(LayoutStyle::default().padding(Insets::new(
                px(Spacing::Space100.dp()),
                inset,
                px(0.0),
                inset,
            ))),
    );
    Field {
        root,
        input,
        placeholder,
        alert,
        line,
        note,
    }
}
