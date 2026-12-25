use mecha_wayland::mechanix_widgets::prelude::{
    Text, TextContextExt, TextOverflow, TextVariant, text,
};
use mecha_wayland::prelude::*;

use super::{Borders, DOT_RADIUS, build_tile, label_spacer, tile_quad};
use crate::util::load_icon;
use services::{BluetoothState, BluetoothStateChanged, ToggleBluetooth};

use assets::icons::bluetooth as svg;

pub struct Bluetooth {
    pub icon: Handle<Icon>,
    pub name: Handle<Text>,
    spacer: Handle<Div>,
    pub dot: Handle<Div>,
    pub icon_on: SpriteId,
    pub icon_off: SpriteId,
    pub icon_connected: SpriteId,
    borders: Borders,
}

pub struct BluetoothBuilder {
    pub borders: Borders,
}

impl Build for BluetoothBuilder {
    type Widget = Bluetooth;
}

impl Widget for Bluetooth {
    type Builder = BluetoothBuilder;

    fn build(b: Self::Builder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        // Off and On (not connected) share the plain glyph; only a connection changes it.
        let icon_on = load_icon(&mut s.resource_mut::<Atlas>(), svg::DEFAULT);
        let icon_off = icon_on;
        let icon_connected = load_icon(&mut s.resource_mut::<Atlas>(), svg::CONNECTED);

        let icon = build_tile(me, s, svg::DEFAULT, b.borders);
        let spacer = label_spacer(me, s);

        // Only shown while connected, so the icon sits centred otherwise.
        // Names too wide for the tile end in an ellipsis. The side padding
        // (percent of the tile's width) keeps the text off the tile borders.
        let name = s.spawn(
            me,
            text("")
                .variant(TextVariant::LabelLarge)
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis)
                .style(
                    LayoutStyle::default()
                        .max_width(percent(100.0))
                        .padding(Insets::new(px(0.0), percent(5.0), px(0.0), percent(5.0)))
                        .shrink(0.0)
                        .hidden(),
                )
                .color(ColorRole::OnSurfaceVariant),
        );
        let dot = s.spawn(
            me,
            div().style(
                LayoutStyle::default()
                    .size(px(DOT_RADIUS), px(DOT_RADIUS))
                    .absolute()
                    .inset(Insets::new(px(8.0), px(10.0), auto(), auto())),
            ),
        );

        *s.component_mut::<NavItem>(me).unwrap() = NavItem(true);
        s.on::<Clicked>(me, |ctx, _| {
            ctx.signal(ToggleBluetooth);
        });

        s.on::<BluetoothStateChanged>(me, |ctx, event| {
            ctx.set_state(event.state.clone());
        });

        Bluetooth {
            icon,
            name,
            spacer,
            dot,
            icon_on,
            icon_off,
            icon_connected,
            borders: b.borders,
        }
    }
}

pub trait BluetoothContext {
    fn set_state(&mut self, state: BluetoothState);
}

impl BluetoothContext for Context<'_, Bluetooth> {
    fn set_state(&mut self, state: BluetoothState) {
        let (icon_on, icon_off, icon_connected, borders) = {
            let me = self.me();
            (me.icon_on, me.icon_off, me.icon_connected, me.borders)
        };
        let is_on = state != BluetoothState::Off;
        let bg_color = if is_on {
            self.color(ColorRole::Surface)
        } else {
            Color::TRANSPARENT
        };
        let border_color = self.color(ColorRole::SecondaryFixedDim);
        let icon_color = self.color(ColorRole::OnSurface);
        let text_color = self.color(ColorRole::OnSurfaceVariant);
        // On alone fills the tile; only a connection adds the dot.
        let is_connected = matches!(state, BluetoothState::Connected { .. });
        let dot_paint = if is_connected {
            Paint::Quad(Quad::new(self.color(ColorRole::Primary)).radius(DOT_RADIUS / 2.0))
        } else {
            Paint::None
        };

        self.set_paint(Paint::Quad(tile_quad(bg_color, border_color, borders)));

        let (sprite, text) = match state {
            BluetoothState::Off => (icon_off, None),
            BluetoothState::Connected { count, name } => (
                icon_connected,
                Some(match name {
                    Some(name) if count == 1 => name,
                    _ if count <= 1 => "Connected".to_string(),
                    _ => format!("{count} devices"),
                }),
            ),
            BluetoothState::On => (icon_on, None),
        };

        let icon_handle = self.me().icon;
        let text_handle = self.me().name;
        let dot_handle = self.me().dot;
        let spacer = self.me().spacer;
        if let Some(mut gap) = self.at(spacer) {
            gap.set_display(if text.is_some() {
                Display::Flex
            } else {
                Display::Hidden
            });
        }

        if let Some(mut ic) = self.at(icon_handle) {
            ic.set_sprite(sprite);
            ic.set_color(icon_color);
        }
        if let Some(mut txt) = self.at(text_handle) {
            txt.set_display(if text.is_some() {
                Display::Flex
            } else {
                Display::Hidden
            });
            txt.set_text(text.unwrap_or_default());
            txt.set_color(text_color);
        }
        if let Some(mut dt) = self.at(dot_handle) {
            dt.set_paint(dot_paint);
        }
    }
}
