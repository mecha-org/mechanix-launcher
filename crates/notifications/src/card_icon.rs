//! A card's icon: the notification's own image; else the sending app's
//! icon, from its desktop entry; else `app_icon` as an icon name; else the
//! app glyph on a tile. Names are looked up in the icon theme. A symbolic
//! icon given as a file is drawn as the same icon found by name would be.

use std::collections::HashMap;

use apps::IconThemeModule;
use mecha_wayland::icons::{IconCache, IconFile, IconTheme, IconsChanged, Recolor, RowIcon};
use mecha_wayland::prelude::*;

use crate::image::{Image, ImageData, is_file};
use crate::notification_store::NotificationStore;
use crate::notify_signal::NotificationSignal;
use crate::style::{color, size, space, text};

/// The glyph's size on its tile.
const GLYPH: f32 = 24.0;

/// The icon of notification `notification`, as the store has it.
pub struct CardIconBuilder {
    pub notification: u32,
}

/// Look the icon up again.
struct UpdateIcon;
impl Event for UpdateIcon {}

pub struct CardIcon {
    notification: u32,
    slot: NodeId,
}

/// The sprites drawn from notifications' own images, by notification
/// (`None` if it couldn't be drawn), shared by its card and banner.
/// Forgotten when the notification is updated or removed; the atlas
/// can't free sprites, so an old one stays in it.
#[derive(Default)]
struct CardImages(HashMap<u32, Option<SpriteId>>);
impl Resource for CardImages {}

impl CardImages {
    fn sprite(&mut self, atlas: &mut Atlas, id: u32, image: &Image) -> Option<SpriteId> {
        *self.0.entry(id).or_insert_with(|| load(atlas, image))
    }
}

/// What the cards' icons need: the icon theme and cache, and the systems
/// that keep the icons current.
pub(crate) fn install(app: &mut App) {
    if app.has_resource::<CardImages>() {
        return;
    }
    app.add_module(IconThemeModule::from_env());
    app.init_resource::<CardImages>()
        .system(|app: &mut App, _: &IconsChanged| refetch(app, None))
        .system(|app: &mut App, e: &NotificationSignal| match e {
            NotificationSignal::UpdateNotification(id) => {
                app.resource_mut::<CardImages>().0.remove(id);
                refetch(app, Some(*id));
            }
            NotificationSignal::RemoveNotification(id, _) => {
                app.resource_mut::<CardImages>().0.remove(id);
            }
            _ => {}
        });
}

/// Have the icons of notification `id`, or of all, looked up again.
pub(crate) fn refetch(app: &mut App, id: Option<u32>) {
    let icons: Vec<NodeId> = app
        .widgets::<CardIcon>()
        .filter(|(_, icon)| id.is_none_or(|id| icon.notification == id))
        .map(|(node, _)| node)
        .collect();
    if !icons.is_empty() {
        app.emit(UpdateIcon, icons);
    }
}

type Fetch = (
    Res<NotificationStore>,
    ResMut<CardImages>,
    ResMut<Atlas>,
    ResMut<IconCache>,
    ResMut<IconTheme>,
);

/// Notification `id`'s icon, by the order the module doc gives.
fn resolve(
    id: u32,
    (store, mut images, mut atlas, mut cache, mut theme): <Fetch as Query>::One<'_>,
) -> RowIcon {
    let glyph = |cache: &mut IconCache, atlas: &mut Atlas, theme: &mut IconTheme| {
        cache.icon(atlas, theme, None, size::ICON)
    };
    let Some(entry) = store.get(id) else {
        return glyph(&mut cache, &mut atlas, &mut theme);
    };
    let notification = &entry.notification;
    match &notification.image {
        Some(Image::Themed(names)) => {
            let names = names.iter().map(String::as_str);
            if let Some(icon) = cache.find(&mut atlas, &mut theme, names, size::ICON) {
                return icon;
            }
        }
        Some(image) => {
            let symbolic = symbolic_file(image)
                .and_then(|file| cache.try_file(&mut atlas, file, size::ICON as u32));
            if let Some(icon) = symbolic {
                return icon;
            }
            if let Some(sprite) = images.sprite(&mut atlas, id, image) {
                return match image {
                    Image::Glyph(_) => RowIcon::Mask(sprite),
                    _ => RowIcon::Image(sprite),
                };
            }
        }
        None => {}
    }
    let app_icon = &notification.app_icon;
    let named = (!app_icon.is_empty() && !is_file(app_icon)).then_some(app_icon.as_str());
    let names = entry.entry_icon.as_deref().into_iter().chain(named);
    cache
        .find(&mut atlas, &mut theme, names, size::ICON)
        .unwrap_or_else(|| glyph(&mut cache, &mut atlas, &mut theme))
}

/// `image` as an icon file to recolour: a path, there, to a symbolic one.
fn symbolic_file(image: &Image) -> Option<IconFile> {
    let Image::Path(path) = image else {
        return None;
    };
    let path = path.strip_prefix("file://").unwrap_or(path);
    let file = IconFile::from_path(path.into())?;
    (file.recolor != Recolor::None).then_some(file)
}

fn square() -> LayoutStyle {
    LayoutStyle::default()
        .size(px(size::ICON), px(size::ICON))
        .shrink(0.0)
}

impl Build for CardIconBuilder {
    type Widget = CardIcon;
}

impl Widget for CardIcon {
    type Builder = CardIconBuilder;

    fn build(b: CardIconBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        // Centred on a collapsed card's text, its title and one body line,
        // and kept there when the card expands below them.
        let collapsed = s.typography(text::CARD_TITLE.variant).line_height
            + space::TITLE_TO_BODY.dp()
            + s.typography(text::CARD_BODY.variant).line_height;
        let top = ((collapsed - size::ICON) / 2.0).max(0.0);
        *s.component_mut::<LayoutStyle>(me).unwrap() = square()
            .relative()
            .align_self(Align::Start)
            .margin(Insets::new(px(top), px(0.0), px(0.0), px(0.0)));

        let holder = s.spawn(me, div().style(square().center()));

        let icon = resolve(b.notification, s.fetch::<Fetch>(me));
        let slot = match icon {
            RowIcon::Image(sprite) => {
                let style = contained(s.resource::<Atlas>(), sprite);
                s.spawn(holder, image(sprite).style(style)).id()
            }
            RowIcon::Mask(sprite) => {
                let (tile, tint) = (
                    s.color(color::ICON_TILE),
                    s.color(ColorRole::OnSurfaceVariant),
                );
                let slot = s.spawn(holder, div().background(tile).style(square().center()));
                s.spawn(slot, glyph(sprite, tint));
                slot.id()
            }
        };

        s.on::<UpdateIcon>(me, move |ctx, _| {
            let notification = ctx.me().notification;
            let icon = resolve(notification, ctx.fetch::<Fetch>());
            let old = ctx.me().slot;
            ctx.remove(old);
            let slot = match icon {
                RowIcon::Image(sprite) => {
                    let style = contained(ctx.resource::<Atlas>(), sprite);
                    ctx.spawn(holder, image(sprite).style(style)).id()
                }
                RowIcon::Mask(sprite) => {
                    let tile = ctx.color(color::ICON_TILE);
                    let tint = ctx.color(ColorRole::OnSurfaceVariant);
                    let slot = ctx.spawn(holder, div().background(tile).style(square().center()));
                    ctx.spawn(slot, glyph(sprite, tint));
                    slot.id()
                }
            };
            ctx.me().slot = slot;
        });
        CardIcon {
            notification: b.notification,
            slot,
        }
    }
}

fn glyph(sprite: SpriteId, tint: Color) -> impl Build {
    icon(sprite)
        .size(Size::new(GLYPH, GLYPH))
        .color(tint)
        .style(
            LayoutStyle::default()
                .size(px(GLYPH), px(GLYPH))
                .shrink(0.0),
        )
}

/// The box an image fills: the icon's square, whatever the screen's scale.
/// An image carries no scale of its own, so one smaller than the square is
/// drawn up to it, filtered when drawn rather than resampled here.
fn contained(atlas: &Atlas, sprite: SpriteId) -> LayoutStyle {
    let (w, h) = fit(atlas.sprite(sprite).size, size::ICON);
    LayoutStyle::default().size(px(w), px(h)).shrink(0.0)
}

/// `natural` scaled, up or down, until its longer side is `side`; nothing
/// for an empty image.
fn fit(natural: Size, side: f32) -> (f32, f32) {
    let (w, h) = (natural.width, natural.height);
    if w <= 0.0 || h <= 0.0 {
        (0.0, 0.0)
    } else if w >= h {
        (side, h * side / w)
    } else {
        (w * side / h, side)
    }
}

fn load(atlas: &mut Atlas, image: &Image) -> Option<SpriteId> {
    let result = match image {
        Image::Path(path) => load_path(atlas, path),
        Image::Png(bytes) => load_png(atlas, bytes),
        Image::Svg(bytes) => load_svg(atlas, bytes.clone()),
        Image::Glyph(svg) => atlas
            .insert_svg(*svg, GLYPH as u32)
            .map_err(|e| e.to_string()),
        Image::Data(data) => to_bitmap(data)
            .ok_or_else(|| "unsupported image-data layout".to_string())
            .and_then(|bitmap| insert_fitted(atlas, bitmap)),
        // Looked up in the icon theme instead.
        Image::Themed(_) => return None,
    };
    result
        .map_err(|e| eprintln!("notification image unusable: {e}"))
        .ok()
}

fn load_path(atlas: &mut Atlas, path: &str) -> Result<SpriteId, String> {
    let path = path.strip_prefix("file://").unwrap_or(path);
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if path.ends_with(".svg") {
        return load_svg(atlas, bytes).map_err(|e| format!("{path}: {e}"));
    }
    load_png(atlas, &bytes).map_err(|e| format!("{path}: {e}"))
}

fn load_svg(atlas: &mut Atlas, svg: Vec<u8>) -> Result<SpriteId, String> {
    atlas
        .insert_svg_image(svg, size::ICON as u32)
        .map_err(|e| e.to_string())
}

fn load_png(atlas: &mut Atlas, png: &[u8]) -> Result<SpriteId, String> {
    let bitmap = Bitmap::from_png(png).map_err(|e| e.to_string())?;
    insert_fitted(atlas, bitmap)
}

fn insert_fitted(atlas: &mut Atlas, bitmap: Bitmap) -> Result<SpriteId, String> {
    let slot = (size::ICON * atlas.scale()).ceil() as u32;
    atlas
        .insert(Class::Image, &shrink(bitmap, slot))
        .map_err(|e| e.to_string())
}

fn shrink(bitmap: Bitmap, slot: u32) -> Bitmap {
    let mut longest = bitmap.width.max(bitmap.height);
    while longest / 2 >= slot.max(1) {
        longest /= 2;
    }
    bitmap.fit(longest)
}

fn to_bitmap(d: &ImageData) -> Option<Bitmap> {
    let channels = match (d.has_alpha, d.channels) {
        (true, 4) => 4,
        (false, 3) => 3,
        _ => return None,
    };
    if d.bits_per_sample != 8 || d.width <= 0 || d.height <= 0 {
        return None;
    }
    let (w, h) = (d.width as usize, d.height as usize);
    let stride = usize::try_from(d.rowstride).ok()?;
    let row_len = w * channels;
    if stride < row_len || d.data.len() < stride * (h - 1) + row_len {
        return None;
    }
    let mut pixels = Vec::with_capacity(w * h * 4);
    for row in 0..h {
        let start = row * stride;
        for px in d.data[start..start + row_len].chunks_exact(channels) {
            pixels.extend_from_slice(&px[..3]);
            pixels.push(if channels == 4 { px[3] } else { 255 });
        }
    }
    Some(Bitmap {
        width: w as u32,
        height: h as u32,
        format: Format::Rgba8,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(width: u32, height: u32) -> Bitmap {
        Bitmap {
            width,
            height,
            format: Format::Rgba8,
            pixels: vec![0; (width * height * 4) as usize],
        }
    }

    /// A red 1x1 PNG.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" fill="#f00"/></svg>"##;

    #[test]
    fn encoded_png_and_svg_are_drawn() {
        let mut atlas = Atlas::new();
        assert!(load(&mut atlas, &Image::Png(PNG.to_vec())).is_some());
        assert!(load(&mut atlas, &Image::Svg(SVG.as_bytes().to_vec())).is_some());
    }

    #[test]
    fn bytes_that_are_not_their_format_are_not_drawn() {
        let mut atlas = Atlas::new();
        assert!(load(&mut atlas, &Image::Png(SVG.as_bytes().to_vec())).is_none());
        assert!(load(&mut atlas, &Image::Svg(PNG.to_vec())).is_none());
        assert!(load(&mut atlas, &Image::Png(b"garbage".to_vec())).is_none());
    }

    #[test]
    fn shrinking_never_drops_below_the_slot() {
        for (w, h, slot) in [
            (100, 100, 60),
            (256, 256, 60),
            (200, 100, 60),
            (512, 512, 120),
        ] {
            let b = shrink(bitmap(w, h), slot);
            let longest = b.width.max(b.height);
            assert!(
                longest >= slot && longest < 2 * slot,
                "{w}x{h} -> {longest} for {slot}"
            );
        }
    }

    #[test]
    fn a_wide_image_keeps_its_shape_inside_the_square() {
        assert_eq!(fit(Size::new(200.0, 100.0), 60.0), (60.0, 30.0));
        assert_eq!(fit(Size::new(50.0, 100.0), 60.0), (30.0, 60.0));
        assert_eq!(fit(Size::new(20.0, 10.0), 60.0), (60.0, 30.0));
    }

    /// A 48px image's box fills the square at any scale.
    #[test]
    fn a_small_image_fills_the_square_at_any_scale() {
        for scale in [1.0, 2.75] {
            let mut atlas = Atlas::new();
            atlas.set_scale(scale);
            let sprite = insert_fitted(&mut atlas, bitmap(48, 24)).unwrap();
            let style = contained(&atlas, sprite);
            assert_eq!(
                (style.width, style.height),
                (Val::Px(size::ICON), Val::Px(size::ICON / 2.0)),
                "at {scale}"
            );
        }
    }

    #[test]
    fn small_images_are_kept_as_they_are() {
        let b = shrink(bitmap(32, 16), 60);
        assert_eq!((b.width, b.height), (32, 16));
    }

    /// An app with icons `img`, `entry` and `named` in a hicolor theme of
    /// its own, and the card icons' systems.
    fn themed_app(test: &str) -> (App, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("card-icon-{}-{test}", std::process::id()));
        let icons = dir.join("icons/hicolor/scalable/apps");
        std::fs::create_dir_all(&icons).unwrap();
        for name in ["img", "entry", "named"] {
            std::fs::write(icons.join(format!("{name}.svg")), SVG).unwrap();
        }
        let index = "[Icon Theme]\nName=Hicolor\nDirectories=scalable/apps\n\n\
                     [scalable/apps]\nSize=48\nMinSize=1\nMaxSize=512\nType=Scalable\n";
        std::fs::write(dir.join("icons/hicolor/index.theme"), index).unwrap();
        let mut app = App::new();
        app.insert_resource(Atlas::new());
        app.init_resource::<NotificationStore>();
        app.add_module(IconThemeModule {
            data_dirs: vec![dir.clone()],
        });
        install(&mut app);
        (app, dir)
    }

    fn add(app: &mut App, image: Option<Image>, app_icon: &str, entry_icon: Option<&str>) -> u32 {
        let notification = crate::notify::Notification {
            image,
            app_icon: app_icon.into(),
            ..Default::default()
        };
        let mut store = app.resource_mut::<NotificationStore>();
        let id = store.add(notification, crate::notification_store::Source::Freedesktop);
        store.get_mut(id).unwrap().entry_icon = entry_icon.map(Into::into);
        id
    }

    fn icon_of(app: &mut App, id: u32) -> RowIcon {
        resolve(id, app.query::<Fetch>())
    }

    fn named(app: &mut App, name: &str) -> RowIcon {
        let (mut cache, mut atlas, mut theme) =
            app.query::<(ResMut<IconCache>, ResMut<Atlas>, ResMut<IconTheme>)>();
        cache
            .find(&mut atlas, &mut theme, [name], size::ICON)
            .unwrap()
    }

    /// A symbolic SVG given as a file is the mask the same icon by name is;
    /// a plain one stays drawn as it is.
    #[test]
    fn a_symbolic_file_is_drawn_as_by_name() {
        let (mut app, dir) = themed_app("symbolic-path");
        let icons = dir.join("icons/hicolor/scalable/apps");
        let symbolic = icons.join("mail-symbolic.svg");
        std::fs::write(&symbolic, SVG).unwrap();
        let by_name = named(&mut app, "mail-symbolic");
        assert!(matches!(by_name, RowIcon::Mask(_)));
        for path in [
            symbolic.display().to_string(),
            format!("file://{}", symbolic.display()),
        ] {
            let id = add(&mut app, Some(Image::Path(path.clone())), "", None);
            assert_eq!(icon_of(&mut app, id), by_name, "{path}");
        }
        let plain = icons.join("img.svg").display().to_string();
        let id = add(&mut app, Some(Image::Path(plain)), "", None);
        assert!(matches!(icon_of(&mut app, id), RowIcon::Image(_)));
        // A missing one falls through to the app's icon.
        let gone = icons.join("gone-symbolic.svg").display().to_string();
        let id = add(&mut app, Some(Image::Path(gone)), "", Some("entry"));
        assert_eq!(icon_of(&mut app, id), named(&mut app, "entry"));
        // The shell's own glyphs are masks, on the tile.
        let id = add(&mut app, Some(Image::Glyph(SVG.as_bytes())), "", None);
        assert!(matches!(icon_of(&mut app, id), RowIcon::Mask(_)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn its_image_then_the_apps_icon_then_app_icon_then_the_glyph() {
        let (mut app, dir) = themed_app("order");
        let img = named(&mut app, "img");
        let entry = named(&mut app, "entry");
        let by_name = named(&mut app, "named");
        assert!(matches!(img, RowIcon::Image(_)));

        let themed = Image::Themed(vec!["missing".into(), "img".into()]);
        let id = add(&mut app, Some(themed), "named", Some("entry"));
        assert_eq!(
            icon_of(&mut app, id),
            img,
            "its own image, first name found"
        );

        let missing = Image::Themed(vec!["missing".into()]);
        let id = add(&mut app, Some(missing), "named", Some("entry"));
        assert_eq!(
            icon_of(&mut app, id),
            entry,
            "the app's, for an image not found"
        );

        let id = add(&mut app, None, "named", None);
        assert_eq!(icon_of(&mut app, id), by_name, "app_icon, as a name");

        let id = add(&mut app, None, "/no/such/file.png", Some("missing"));
        assert!(matches!(icon_of(&mut app, id), RowIcon::Mask(_)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn its_own_image_is_drawn_once_until_the_notification_is_updated() {
        let (mut app, dir) = themed_app("own");
        let id = add(&mut app, Some(Image::Png(PNG.to_vec())), "", None);
        let RowIcon::Image(first) = icon_of(&mut app, id) else {
            panic!("the PNG is drawn");
        };
        assert_eq!(icon_of(&mut app, id), RowIcon::Image(first), "drawn once");

        // Updated: drawn again from the new notification.
        app.signal(NotificationSignal::UpdateNotification(id));
        app.flush();
        let RowIcon::Image(second) = icon_of(&mut app, id) else {
            panic!("the PNG is drawn");
        };
        assert_ne!(second, first);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
