//! A notification's own icon.
//!
//! The portal sends it as `("themed", as names)`, tried in order, or as
//! `("file-descriptor", h)`, a file holding a PNG or an SVG. Anything else,
//! or a file in another format, is no icon.
//!
//! Not supported yet:
//!
//! - A JPEG file, which the portal allows: a card's image is a PNG, an SVG
//!   or a path, and nothing here decodes a JPEG.
//! - An icon given as a plain string, one themed name, which the portal
//!   still accepts.
//! - `("bytes", ay)`: version 2 of the backend never sends it.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use apps::{IconDirs, IconFile};
use mecha_wayland::dbus::UnixFd;
use mecha_wayland::prelude::*;
use notifications::image::Image;

/// The most read from an icon's file; a larger one is no icon.
const MAX_BYTES: u64 = 4 << 20;

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The image the portal's `icon` value names; `None` if it names none
/// that can be drawn.
pub(super) fn icon(value: &Value, icon_dirs: &IconDirs) -> Option<Image> {
    let Value::Struct(fields) = unwrapped(value) else {
        return None;
    };
    let [kind, data] = fields.as_slice() else {
        return None;
    };
    match (unwrapped(kind), unwrapped(data)) {
        (Value::Str(kind), Value::Array { items, .. }) if kind == "themed" => items
            .iter()
            .find_map(|name| match unwrapped(name) {
                Value::Str(name) => icon_dirs.find(name),
                _ => None,
            })
            .map(file_image),
        (Value::Str(kind), Value::Fd(fd)) if kind == "file-descriptor" => encoded(read(fd)?),
        _ => None,
    }
}

/// An icon file, as a card's image.
pub(super) fn file_image(file: IconFile) -> Image {
    match file {
        IconFile::Svg(path) | IconFile::Png(path) => Image::Path(path.to_string_lossy().into()),
    }
}

/// `value` without the variants around it.
pub(super) fn unwrapped(mut value: &Value) -> &Value {
    while let Value::Variant(inner) = value {
        value = inner;
    }
    value
}

/// The whole of `fd`'s file, from its start. `None` for a file larger than
/// [`MAX_BYTES`], or for an fd that cannot seek (a pipe or a socket, which
/// could keep the read waiting).
fn read(fd: &UnixFd) -> Option<Vec<u8>> {
    let mut file = File::from(fd.try_clone_owned().ok()?);
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_BYTES).then_some(bytes)
}

/// `bytes` as a PNG or an SVG, by their content.
fn encoded(bytes: Vec<u8>) -> Option<Image> {
    if bytes.starts_with(PNG_MAGIC) {
        return Some(Image::Png(bytes));
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    (head.starts_with('<') && head.contains("<svg")).then(|| Image::Svg(bytes))
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::fd::OwnedFd;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::notification::sender::tests::installed;

    /// A red 1x1 PNG.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    const SVG: &str = "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>";
    /// The start of a JPEG.
    const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F'];

    fn dirs() -> IconDirs {
        installed().icon_dirs
    }

    fn themed(names: &[&str]) -> Value {
        let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        Value::Variant(Box::new(Value::Struct(vec![
            Value::Str("themed".into()),
            Value::Variant(Box::new(Value::from_typed(&names))),
        ])))
    }

    fn by_fd(fd: OwnedFd) -> Value {
        Value::Variant(Box::new(Value::Struct(vec![
            Value::Str("file-descriptor".into()),
            Value::Variant(Box::new(Value::Fd(UnixFd::new(fd)))),
        ])))
    }

    /// A file holding `bytes`, its offset left at the end as a writer
    /// leaves it.
    fn file(bytes: &[u8]) -> OwnedFd {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("portal-icon-{}-{n}", std::process::id()));
        let mut f = File::options()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        f.write_all(bytes).unwrap();
        let _ = std::fs::remove_file(&path);
        f.into()
    }

    #[test]
    fn a_themed_icon_is_the_first_name_found() {
        let found = icon(&themed(&["no-such-icon", "chat"]), &dirs());
        assert!(matches!(&found, Some(Image::Path(p)) if p.ends_with("chat.svg")));
        assert!(icon(&themed(&["no-such-icon"]), &dirs()).is_none());
        assert!(icon(&themed(&[]), &dirs()).is_none());
    }

    #[test]
    fn a_png_or_svg_file_is_read_from_its_start() {
        let png = icon(&by_fd(file(PNG)), &dirs());
        assert!(matches!(&png, Some(Image::Png(b)) if b == PNG));
        let svg = icon(&by_fd(file(SVG.as_bytes())), &dirs());
        assert!(matches!(&svg, Some(Image::Svg(b)) if b == SVG.as_bytes()));
    }

    #[test]
    fn a_file_in_another_format_is_no_icon() {
        assert!(icon(&by_fd(file(JPEG)), &dirs()).is_none());
        assert!(icon(&by_fd(file(b"garbage")), &dirs()).is_none());
        assert!(icon(&by_fd(file(b"")), &dirs()).is_none());
    }

    #[test]
    fn a_file_too_large_is_no_icon() {
        let mut big = PNG.to_vec();
        big.resize(MAX_BYTES as usize + 1, 0);
        assert!(icon(&by_fd(file(&big)), &dirs()).is_none());
    }

    #[test]
    fn a_pipe_is_not_waited_on() {
        let (reader, _writer) = std::io::pipe().unwrap();
        assert!(icon(&by_fd(reader.into()), &dirs()).is_none());
    }

    #[test]
    fn other_shapes_are_no_icon() {
        let bytes = Value::Struct(vec![
            Value::Str("bytes".into()),
            Value::Variant(Box::new(Value::from_typed(&PNG.to_vec()))),
        ]);
        assert!(icon(&bytes, &dirs()).is_none());
        assert!(icon(&Value::Str("chat".into()), &dirs()).is_none());
        assert!(icon(&Value::Struct(vec![Value::Str("themed".into())]), &dirs()).is_none());
    }
}
