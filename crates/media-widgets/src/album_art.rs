use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

use mecha_wayland::prelude::*;
use percent_encoding::percent_decode_str;

use crate::style::ART_TILE;

/// Logical size album art is decoded at, whichever card shows it. Images
/// are kept at up to twice this in device pixels, so they stay sharp in
/// cards a little bigger than this too.
pub const ART_RASTER: f32 = 72.0;

/// Album art already in the atlas, by URL, shared by every media card.
///
/// The atlas never frees a sprite, and each keeps a copy of its pixels,
/// so decoding the same art again would cost memory for good as well as
/// the decode on the UI thread. With this, a track's art is decoded once
/// however many cards show it and however often it comes back. Only
/// successes are kept: a player may write the file after announcing it.
#[derive(Default)]
pub struct ArtCache {
    sprites: HashMap<String, SpriteId>,
}
impl Resource for ArtCache {}

/// Installs the shared [`ArtCache`]. Call before spawning any card that
/// shows art; later calls do nothing.
pub fn install(app: &mut App) {
    if !app.has_resource::<ArtCache>() {
        app.init_resource::<ArtCache>();
    }
}

/// The sprite for `url`: the cached one, or a fresh decode that is then
/// cached. Panics if [`install`] hasn't run.
fn sprite_for(cache: &mut ArtCache, atlas: &mut Atlas, url: &str) -> Option<SpriteId> {
    if let Some(&sprite) = cache.sprites.get(url) {
        return Some(sprite);
    }
    let sprite = load(atlas, url)?;
    cache.sprites.insert(url.to_owned(), sprite);
    Some(sprite)
}

pub struct AlbumArt {
    holder: NodeId,
    slot: NodeId,
    url: Option<String>,
    radius: f32,
}

pub struct AlbumArtBuilder {
    pub url: Option<String>,
    /// The art's own box: the host decides its size. The tile fills it and
    /// the image is fitted inside, keeping its shape.
    pub style: LayoutStyle,
    /// Corner radius of the tile and the image.
    pub radius: f32,
}

impl Build for AlbumArtBuilder {
    type Widget = AlbumArt;
}

impl Widget for AlbumArt {
    type Builder = AlbumArtBuilder;

    fn build(b: AlbumArtBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        *s.component_mut::<LayoutStyle>(me).unwrap() = b.style;

        let tile = s.color(ART_TILE);
        let holder = s
            .spawn(
                me,
                div()
                    .background(tile)
                    .radius(b.radius)
                    .style(fill().center()),
            )
            .id();
        let sprite = b.url.as_deref().and_then(|url| {
            let (mut cache, mut atlas) = s.fetch::<(ResMut<ArtCache>, ResMut<Atlas>)>(me);
            sprite_for(&mut cache, &mut atlas, url)
        });
        let slot = match sprite {
            Some(sprite) => {
                let style = contained(s.resource::<Atlas>(), sprite);
                s.spawn(holder, image(sprite).radius(b.radius).style(style))
                    .id()
            }
            None => s.spawn(holder, div()).id(),
        };

        AlbumArt {
            holder,
            slot,
            url: b.url,
            radius: b.radius,
        }
    }
}

pub trait AlbumArtExt {
    fn set_art(&mut self, url: Option<String>);
}

impl AlbumArtExt for Context<'_, AlbumArt> {
    fn set_art(&mut self, url: Option<String>) {
        if self.me().url == url {
            return;
        }
        let radius = self.me().radius;
        let sprite = url.as_deref().and_then(|url| {
            let (mut cache, mut atlas) = self.fetch::<(ResMut<ArtCache>, ResMut<Atlas>)>();
            sprite_for(&mut cache, &mut atlas, url)
        });

        let (holder, old) = (self.me().holder, self.me().slot);
        self.remove(old);
        let slot = match sprite {
            Some(sprite) => {
                let style = contained(self.resource::<Atlas>(), sprite);
                self.spawn(holder, image(sprite).radius(radius).style(style))
                    .id()
            }
            None => self.spawn(holder, div()).id(),
        };
        self.me().slot = slot;
        self.me().url = url;
    }
}

fn fill() -> LayoutStyle {
    LayoutStyle::default()
        .width(percent(100.0))
        .height(percent(100.0))
        .shrink(0.0)
}

/// The sprite's shape, scaled to fit inside the tile.
fn contained(atlas: &Atlas, sprite: SpriteId) -> LayoutStyle {
    let natural = atlas.sprite(sprite).size;
    let longest = natural.width.max(natural.height);
    if longest <= 0.0 {
        return fill();
    }
    LayoutStyle::default()
        .size(
            percent(natural.width / longest * 100.0),
            percent(natural.height / longest * 100.0),
        )
        .shrink(0.0)
}

/// The local file a `file://` URL names, percent-decoded, as players
/// encode spaces and non-ASCII names. `None` for other schemes and hosts.
fn file_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let bytes: Vec<u8> = percent_decode_str(path).collect();
    Some(PathBuf::from(OsString::from_vec(bytes)))
}

// TODO: Add support for https based URI
fn load(atlas: &mut Atlas, url: &str) -> Option<SpriteId> {
    let file = file_path(url)?;
    let path = file.display();
    let bytes = std::fs::read(&file)
        .map_err(|e| eprintln!("[media] album art {path}: {e}"))
        .ok()?;
    if file.extension().is_some_and(|e| e == "svg") {
        return atlas
            .insert_svg_image(bytes, ART_RASTER as u32)
            .map_err(|e| eprintln!("[media] album art {path}: {e}"))
            .ok();
    }
    let bitmap = Bitmap::from_png(&bytes)
        .map_err(|e| eprintln!("[media] album art {path}: {e}"))
        .ok()?;

    let slot = (ART_RASTER * atlas.scale()).ceil() as u32;
    atlas
        .insert(Class::Image, &bitmap.fit(2 * slot - 1))
        .map_err(|e| eprintln!("[media] album art {path}: {e}"))
        .ok()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::file_path;

    #[test]
    fn file_urls_are_percent_decoded() {
        assert_eq!(
            file_path("file:///home/mecha/Music/Big%20Buck%20Bunny/cover.jpg").as_deref(),
            Some(Path::new("/home/mecha/Music/Big Buck Bunny/cover.jpg"))
        );
        assert_eq!(
            file_path("file:///tmp/caf%C3%A9.png").as_deref(),
            Some(Path::new("/tmp/café.png"))
        );
        assert_eq!(
            file_path("file://localhost/tmp/a.png").as_deref(),
            Some(Path::new("/tmp/a.png"))
        );
    }

    #[test]
    fn other_schemes_and_hosts_are_not_files() {
        assert_eq!(file_path("https://example.org/a.png"), None);
        assert_eq!(file_path("file://example.org/a.png"), None);
        assert_eq!(file_path("/tmp/a.png"), None);
    }
}
