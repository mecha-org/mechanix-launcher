use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use mecha_wayland::prelude::*;
use percent_encoding::percent_decode_str;
use url::{Position, Url};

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

/// Largest raster decoded, per side and in decoded bytes; bigger art is
/// skipped. The art is shown at a few hundred pixels, and the 3000px
/// covers stores ship fit. A full-size RGBA decode is 36 MiB, briefly
/// doubled while it is converted, all freed once it's scaled down.
const MAX_SIDE: u32 = 3072;
const MAX_ALLOC: u64 = 40 << 20;

/// Base64 as `data:` URLs carry it in practice: padding optional, stray
/// bits after the last character ignored.
const FORGIVING_BASE64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// Where an art URL's image is.
#[derive(Debug, PartialEq)]
enum Location {
    /// A local file, its name already percent-decoded.
    File(PathBuf),
    /// Bytes carried in the URL itself, and whether its MIME type is SVG.
    Data { bytes: Vec<u8>, svg: bool },
}

/// Find the image an art URL names, without touching the disk.
///
/// - `file://` URLs, escaped or not: Elisa sends spaces as they are, and
///   [`Url`] escapes them before decoding the path again.
/// - `data:` URLs: Elisa sends embedded covers as `data:image/png;base64,…`.
/// - Bare absolute paths, which some players send instead of a URL.
// TODO: Support https:// art (Spotify, some web players): fetch it on a
// worker thread and keep it in a disk cache.
// TODO: When a player sends no artUrl, read the cover embedded in the
// track (xesam:url), or a cover.jpg / folder.jpg beside it.
// TODO: Read and decode off the UI thread: a large cover stalls it.
fn locate(url: &str) -> Result<Location, String> {
    if url.starts_with('/') {
        return Ok(Location::File(PathBuf::from(url)));
    }
    let parsed = Url::parse(url).map_err(|e| format!("{url}: {e}"))?;
    match parsed.scheme() {
        "file" => parsed
            .to_file_path()
            .map(Location::File)
            .map_err(|()| format!("{url}: not a local file")),
        // Everything after "data:": a raw SVG may hold '?' or '#'.
        "data" => data_url(&parsed[Position::BeforePath..]),
        scheme => Err(format!("{scheme}: URLs not supported")),
    }
}

/// The body of a `data:` URL: `[<mime>][;params][;base64],<payload>`.
fn data_url(body: &str) -> Result<Location, String> {
    let (meta, payload) = body.split_once(',').ok_or("data: URL without ','")?;
    let meta = meta.to_ascii_lowercase();
    let mut params = meta.split(';').map(str::trim);
    let svg = params.next() == Some("image/svg+xml");
    let base64 = params.any(|p| p == "base64");

    let payload: Vec<u8> = percent_decode_str(payload).collect();
    let bytes = if base64 {
        let mut clean = payload;
        clean.retain(|b| !b.is_ascii_whitespace());
        FORGIVING_BASE64
            .decode(clean)
            .map_err(|e| format!("data: URL: base64: {e}"))?
    } else {
        payload
    };
    Ok(Location::Data { bytes, svg })
}

/// Load the art at `url` into the atlas, logging why if it can't.
fn load(atlas: &mut Atlas, url: &str) -> Option<SpriteId> {
    let (bytes, svg, name) = match locate(url) {
        Ok(Location::File(path)) => match std::fs::read(&path) {
            Ok(bytes) => (bytes, has_svg_extension(&path), path.display().to_string()),
            Err(e) => {
                eprintln!("[media] album art {}: {e}", path.display());
                return None;
            }
        },
        Ok(Location::Data { bytes, svg }) => (bytes, svg, "data: URL".to_owned()),
        Err(e) => {
            eprintln!("[media] album art {e}");
            return None;
        }
    };
    let svg = svg || looks_like_svg(&bytes);
    insert(atlas, bytes, svg)
        .map_err(|e| eprintln!("[media] album art {name}: {e}"))
        .ok()
}

fn insert(atlas: &mut Atlas, bytes: Vec<u8>, svg: bool) -> Result<SpriteId, String> {
    if svg {
        return atlas
            .insert_svg_image(bytes, ART_RASTER as u32)
            .map_err(|e| e.to_string());
    }
    let bitmap = decode(&bytes).map_err(|e| e.to_string())?;
    let slot = (ART_RASTER * atlas.scale()).ceil() as u32;
    atlas
        .insert(Class::Image, &bitmap.fit(2 * slot - 1))
        .map_err(|e| e.to_string())
}

fn has_svg_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("svgz"))
}

/// SVG by content, for files named without an extension.
fn looks_like_svg(bytes: &[u8]) -> bool {
    let start = bytes.trim_ascii_start();
    start.starts_with(b"<svg") || start.starts_with(b"<?xml")
}

/// Decode a raster image (PNG, JPEG, WebP, GIF's first frame, BMP) to
/// `Rgba8`. The format comes from the bytes, not the name or MIME type:
/// players write art to files with no extension (Audacious), or label a
/// JPEG as PNG (Elisa). EXIF rotation is applied.
fn decode(bytes: &[u8]) -> image::ImageResult<Bitmap> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);

    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);

    let rgba = image.into_rgba8();
    Ok(Bitmap {
        width: rgba.width(),
        height: rgba.height(),
        format: Format::Rgba8,
        pixels: rgba.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Location, decode, locate};

    fn file(path: &str) -> Result<Location, String> {
        Ok(Location::File(PathBuf::from(path)))
    }

    #[test]
    fn file_urls() {
        let cases = [
            (
                "file:///home/mecha/Big%20Buck%20Bunny/cover.jpg",
                "/home/mecha/Big Buck Bunny/cover.jpg",
            ),
            // Elisa doesn't escape spaces.
            (
                "file:///home/mecha/Big Buck Bunny/cover.jpg",
                "/home/mecha/Big Buck Bunny/cover.jpg",
            ),
            ("file:///tmp/caf%C3%A9.png", "/tmp/café.png"),
            ("file:///tmp/50% off.png", "/tmp/50% off.png"),
            ("file://localhost/tmp/a.png", "/tmp/a.png"),
            ("/tmp/bare path.png", "/tmp/bare path.png"),
        ];
        for (url, path) in cases {
            assert_eq!(locate(url), file(path), "{url}");
        }
    }

    #[test]
    fn data_urls() {
        let data = |bytes: &[u8], svg| {
            Ok(Location::Data {
                bytes: bytes.to_vec(),
                svg,
            })
        };
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0];
        assert_eq!(locate("data:image/png;base64,/9j/4A=="), data(&jpeg, false));
        // No padding, wrapped lines, odd case.
        assert_eq!(locate("data:IMAGE/PNG;Base64,/9j/\n4A"), data(&jpeg, false));
        assert_eq!(
            locate("data:image/svg+xml;charset=utf-8,%3Csvg%2F%3E"),
            data(b"<svg/>", true)
        );
        // Unescaped SVG keeps what URL parsing would split off.
        assert_eq!(
            locate("data:image/svg+xml,<?xml?><svg fill='#fff'/>"),
            data(b"<?xml?><svg fill='#fff'/>", true)
        );
        assert!(locate("data:image/png;base64").is_err());
    }

    #[test]
    fn unsupported_urls() {
        assert!(locate("https://example.org/a.png").is_err());
        assert!(locate("file://example.org/a.png").is_err());
        assert!(locate("image://cover/a.png").is_err());
        assert!(locate("relative/a.png").is_err());
    }

    #[test]
    fn raster_format_comes_from_content() {
        use image::{ImageFormat, RgbImage};
        let image = RgbImage::from_pixel(3, 2, image::Rgb([200, 10, 10]));
        for format in [
            ImageFormat::Png,
            ImageFormat::Jpeg,
            ImageFormat::WebP,
            ImageFormat::Gif,
            ImageFormat::Bmp,
        ] {
            let mut bytes = Vec::new();
            image
                .write_to(&mut std::io::Cursor::new(&mut bytes), format)
                .unwrap();
            let bitmap = decode(&bytes).unwrap();
            assert_eq!((bitmap.width, bitmap.height), (3, 2), "{format:?}");
            assert_eq!(bitmap.pixels.len(), 3 * 2 * 4);
        }
        assert!(decode(b"not an image").is_err());
    }
}
