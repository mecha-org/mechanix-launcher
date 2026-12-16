//! The row under the title: what is being opened. A file shows its name,
//! what kind of file it is, and its size when the URI says where it is; a
//! link shows itself.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

use mecha_wayland::prelude::*;
use percent_encoding::percent_decode_str;
use prompt::picker::{self, PickerSubject};

use super::super::Chooser;

/// The row's glyphs.
#[derive(Debug, Clone, Copy)]
pub(super) struct Glyphs {
    pub(super) image: SpriteId,
    pub(super) file: SpriteId,
    pub(super) link: SpriteId,
}

impl Glyphs {
    /// Rasterised at the picker's icon size; blank if one doesn't load.
    pub(super) fn load(atlas: &mut Atlas) -> Self {
        let mut load = |svg, name| prompt::icon(atlas, svg, picker::ICON, name);
        Self {
            image: load(assets::icons::IMAGE, "image"),
            file: load(assets::icons::FILE, "file"),
            link: load(assets::icons::LINK, "link"),
        }
    }
}

/// The subject of `chooser`; none without a filename or URI. File types
/// are described from the shared MIME database in `data_dirs`.
pub(super) fn subject(
    chooser: &Chooser,
    data_dirs: &[PathBuf],
    glyphs: Glyphs,
) -> Option<PickerSubject> {
    let path = chooser.uri.as_deref().and_then(file_path);
    let label = match (&chooser.filename, &path) {
        (Some(name), _) => name.clone(),
        (None, Some(path)) => path.file_name()?.to_string_lossy().into_owned(),
        (None, None) => {
            return Some(PickerSubject {
                icon: Some(glyphs.link),
                label: chooser.uri.clone()?,
                detail: None,
            });
        }
    };
    let content_type = chooser.content_type.as_deref();
    let kind = content_type.and_then(|t| describe(data_dirs, t));
    let size = path
        .and_then(|p| std::fs::metadata(p).ok())
        .filter(std::fs::Metadata::is_file)
        .map(|m| format_size(m.len()));
    let detail = match (kind, size) {
        (Some(kind), Some(size)) => Some(format!("{kind} · {size}")),
        (kind, size) => kind.or(size),
    };
    let image = content_type.is_some_and(|t| t.starts_with("image/"));
    Some(PickerSubject {
        icon: Some(if image { glyphs.image } else { glyphs.file }),
        label,
        detail,
    })
}

/// The local path of a `file://` URI; none for any other URI.
fn file_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let bytes: Vec<u8> = percent_decode_str(path).collect();
    Some(PathBuf::from(OsString::from_vec(bytes)))
}

/// `content_type`'s English description, such as "PNG image": the
/// untranslated `<comment>` of its `mime/<type>.xml` in the first data dir
/// that has one.
fn describe(data_dirs: &[PathBuf], content_type: &str) -> Option<String> {
    let (media, sub) = content_type.split_once('/')?;
    // Not a path out of the MIME dir.
    let plain = |s: &str| !s.is_empty() && !s.contains(['/', '\\']) && s != "." && s != "..";
    if !plain(media) || !plain(sub) {
        return None;
    }
    data_dirs.iter().find_map(|dir| {
        let file = dir.join("mime").join(media).join(format!("{sub}.xml"));
        comment(&std::fs::read_to_string(file).ok()?)
    })
}

/// The text of the first `<comment>` with no `xml:lang`.
fn comment(xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let text = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("comment") && !n.has_attribute((roxmltree::NS_XML_URI, "lang")))?
        .text()?
        .trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// `bytes` in decimal units, one decimal past bytes: "1.4 MB".
fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return if bytes == 1 {
            "1 byte".to_owned()
        } else {
            format!("{bytes} bytes")
        };
    }
    let mut size = bytes as f64 / 1000.0;
    let mut unit = 0;
    while size >= 999.95 && unit < UNITS.len() - 1 {
        size /= 1000.0;
        unit += 1;
    }
    format!("{size:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    fn tmp() -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("portal-subject-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn glyphs() -> Glyphs {
        let mut atlas = Atlas::new();
        let mut one = || {
            atlas
                .insert(
                    Class::Icon,
                    &Bitmap {
                        width: 1,
                        height: 1,
                        format: Format::R8,
                        pixels: vec![255],
                    },
                )
                .unwrap()
        };
        Glyphs {
            image: one(),
            file: one(),
            link: one(),
        }
    }

    fn chooser(filename: Option<&str>, uri: Option<&str>, content_type: Option<&str>) -> Chooser {
        Chooser {
            handle: "/r".into(),
            app_id: String::new(),
            choices: Vec::new(),
            last_choice: None,
            content_type: content_type.map(Into::into),
            filename: filename.map(Into::into),
            uri: uri.map(Into::into),
        }
    }

    /// A data dir describing `image/png`, a translation listed before the
    /// English.
    fn mime_dir() -> PathBuf {
        let d = tmp();
        fs::create_dir_all(d.join("mime/image")).unwrap();
        fs::write(
            d.join("mime/image/png.xml"),
            "<?xml version=\"1.0\"?>\n<mime-type xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\" type=\"image/png\">\n  <comment xml:lang=\"de\">PNG-Bild</comment>\n  <comment>PNG image</comment>\n</mime-type>\n",
        )
        .unwrap();
        d
    }

    #[test]
    fn a_local_file_shows_its_name_kind_and_size() {
        let dir = mime_dir();
        let file = dir.join("my photo.png");
        fs::write(&file, vec![0u8; 1_400_000]).unwrap();
        let uri = format!("file://{}", file.display()).replace(' ', "%20");
        let g = glyphs();
        let s = subject(&chooser(None, Some(&uri), Some("image/png")), &[dir], g).unwrap();
        assert_eq!(s.label, "my photo.png");
        assert_eq!(s.detail.as_deref(), Some("PNG image · 1.4 MB"));
        assert_eq!(s.icon, Some(g.image));
    }

    #[test]
    fn a_filename_alone_shows_its_kind() {
        let g = glyphs();
        let s = subject(
            &chooser(Some("photo.png"), None, Some("image/png")),
            &[mime_dir()],
            g,
        )
        .unwrap();
        assert_eq!(s.label, "photo.png");
        assert_eq!(s.detail.as_deref(), Some("PNG image"));
    }

    #[test]
    fn other_files_get_the_file_glyph_and_unknown_kinds_no_detail() {
        let g = glyphs();
        let s = subject(
            &chooser(Some("notes.odt"), None, Some("application/x-unknown")),
            &[mime_dir()],
            g,
        )
        .unwrap();
        assert_eq!(s.icon, Some(g.file));
        assert_eq!(s.detail, None);
    }

    #[test]
    fn a_link_shows_itself() {
        let g = glyphs();
        let s = subject(
            &chooser(
                None,
                Some("https://example.org"),
                Some("x-scheme-handler/https"),
            ),
            &[mime_dir()],
            g,
        )
        .unwrap();
        assert_eq!(s.label, "https://example.org");
        assert_eq!(s.icon, Some(g.link));
        assert_eq!(s.detail, None);
    }

    #[test]
    fn nothing_to_show_is_no_subject() {
        assert!(subject(&chooser(None, None, Some("image/png")), &[], glyphs()).is_none());
    }

    #[test]
    fn content_types_stay_inside_the_mime_dir() {
        assert_eq!(describe(&[mime_dir()], "../image/png"), None);
        assert_eq!(describe(&[mime_dir()], "image/../png"), None);
    }

    #[test]
    fn sizes_read_like_the_design() {
        assert_eq!(format_size(1), "1 byte");
        assert_eq!(format_size(999), "999 bytes");
        assert_eq!(format_size(1_000), "1.0 kB");
        assert_eq!(format_size(1_400_000), "1.4 MB");
        assert_eq!(format_size(999_960), "1.0 MB");
        assert_eq!(format_size(3_200_000_000), "3.2 GB");
    }
}
