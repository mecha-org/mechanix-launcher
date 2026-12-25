use crate::card::restyle;
use crate::style::{color, size, space};
use mecha_wayland::prelude::*;

const DOTS: &[u8] = include_bytes!("../assets/dots-vertical.svg");
const CLOSE: &[u8] = include_bytes!("../assets/close.svg");

#[derive(Clone, Copy)]
pub enum CardOption {
    Options,
    Dismiss,
}

pub struct CardOptionsPressed {
    pub option: CardOption,
    /// What tapped it; `None` by key.
    pub contact: Option<ContactId>,
}
impl Event for CardOptionsPressed {}

/// To the card: slide back over its options.
pub struct HideOptions;
impl Event for HideOptions {}

impl CardOption {
    pub const ALL: [Self; 2] = [Self::Options, Self::Dismiss];

    fn glyph(self) -> &'static [u8] {
        match self {
            Self::Options => DOTS,
            Self::Dismiss => CLOSE,
        }
    }

    fn fill(self) -> Option<ColorRole> {
        match self {
            Self::Options => Some(color::OPTIONS),
            Self::Dismiss => None,
        }
    }
}

pub struct CardOptionsBuilder {
    pub card: NodeId,
}

pub struct CardOptions {
    buttons: [Handle<Div>; 2],
}

impl CardOptions {
    /// Where the navigation focus goes when they are revealed: not on the
    /// one that clears the card.
    pub fn first(&self) -> NodeId {
        self.buttons[0].id()
    }
}

impl Build for CardOptionsBuilder {
    type Widget = CardOptions;
}

impl Widget for CardOptions {
    type Builder = CardOptionsBuilder;

    fn build(builder: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = style(0.0);
        s.component_mut::<Viewport>(me).unwrap().clip = true;

        let card = builder.card;
        *s.component_mut::<NavGroup>(me).unwrap() = nav_group(0.0);
        s.on::<NavBack>(me, move |ctx, _| ctx.emit(HideOptions, card));
        let buttons = CardOption::ALL.map(|option| {
            let mut button = div().style(button_style());
            if let Some(fill) = option.fill() {
                button = button.background(s.color(fill));
            }
            let button = s.spawn(me, button);

            let glyph = s
                .resource_mut::<Atlas>()
                .insert_svg(option.glyph(), size::SWIPE_ICON as u32)
                .expect("embedded swipe glyph is a valid SVG");
            s.spawn(button, icon(glyph).color(s.color(color::SWIPE_ICON)));

            s.clickable(button, move |ctx, e| {
                let pressed = CardOptionsPressed {
                    option,
                    contact: e.contact,
                };
                ctx.emit(pressed, card);
            });
            button
        });

        CardOptions { buttons }
    }
}

pub fn reveal(n: &mut Context<'_, CardOptions>, offset: f32) {
    restyle(n, style(offset));
    if let Some(mut group) = n.component_mut::<NavGroup>() {
        *group = nav_group(offset);
    }
}

/// Closed, the buttons are only clipped away, still laid out: the focus
/// stays off them.
fn nav_group(offset: f32) -> NavGroup {
    if offset < 0.0 {
        NavGroup::row().entry(NavEntry::First)
    } else {
        NavGroup::inert()
    }
}

/// How far the card opens: both buttons, each after a gap.
pub fn open_width(n: &mut Context<'_, CardOptions>) -> f32 {
    let buttons = n.me().buttons;
    let mut width = 0.0;
    for button in buttons {
        let Some(b) = n.at(button) else { continue };
        let Some(layout) = b.component::<ComputedLayout>() else {
            continue;
        };
        width += layout.rect.width() + space::SWIPE_GAP.dp();
    }
    width
}

/// As wide as its icon and padding.
fn button_style() -> LayoutStyle {
    LayoutStyle::default()
        .shrink(0.0)
        .center()
        .padding(Insets::symmetric(px(space::SWIPE_BUTTON_X.dp()), px(0.0)))
}

fn style(offset: f32) -> LayoutStyle {
    let gap = space::SWIPE_GAP.dp();
    LayoutStyle::default()
        .row()
        .absolute()
        .inset(Insets::new(px(0.0), px(0.0), px(0.0), auto()))
        .width(px((-offset - gap).max(0.0)))
        .gap(px(gap))
}
