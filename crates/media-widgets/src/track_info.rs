use mecha_wayland::mechanix_widgets as mw;
use mecha_wayland::mechanix_widgets::prelude::TextContextExt;
use mecha_wayland::prelude::*;

/// How one line of track text is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineStyle {
    pub variant: TextVariant,
    pub color: ColorRole,
}

/// The track's title above its artist, each on one ellipsised line.
pub struct TrackInfo {
    title: Handle<mw::Text>,
    artist: Handle<mw::Text>,
}

pub struct TrackInfoBuilder {
    pub title: String,
    pub artist: String,
    pub title_style: LineStyle,
    pub artist_style: LineStyle,
    /// Space between the title and the artist, in logical pixels.
    pub gap: f32,
}

impl Build for TrackInfoBuilder {
    type Widget = TrackInfo;
}

impl Widget for TrackInfo {
    type Builder = TrackInfoBuilder;

    fn build(b: TrackInfoBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = LayoutStyle::default()
            .column()
            .width(percent(100.0))
            .min_width(px(0.0))
            .gap(px(b.gap));

        let title = s.spawn(me, line(b.title, b.title_style));
        let artist = s.spawn(me, line(b.artist, b.artist_style));

        TrackInfo { title, artist }
    }
}

pub trait TrackInfoExt {
    fn set_track(&mut self, title: String, artist: String);
    /// Override the font sizes the styles' variants give, for hosts that
    /// scale text with their card.
    fn set_text_sizes(&mut self, title: f32, artist: f32);
}

impl TrackInfoExt for Context<'_, TrackInfo> {
    fn set_track(&mut self, title: String, artist: String) {
        let (title_node, artist_node) = (self.me().title, self.me().artist);
        if let Some(mut n) = self.at(title_node) {
            n.set_text(title);
        }
        if let Some(mut n) = self.at(artist_node) {
            n.set_text(artist);
        }
    }

    fn set_text_sizes(&mut self, title: f32, artist: f32) {
        let (title_node, artist_node) = (self.me().title, self.me().artist);
        if let Some(mut n) = self.at(title_node) {
            n.set_size(title);
        }
        if let Some(mut n) = self.at(artist_node) {
            n.set_size(artist);
        }
    }
}

fn line(content: String, style: LineStyle) -> mw::TextBuilder {
    mw::text(content)
        .variant(style.variant)
        .color(style.color)
        .max_lines(1)
        .overflow(TextOverflow::Ellipsis)
        .style(LayoutStyle::default().max_width(percent(100.0)))
}
