//! Moves an arrived file to the user's downloads, never over another.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// The user's download folder: as `user-dirs.dirs` names it, else
/// `~/Downloads`.
pub(crate) fn downloads() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    fs::read_to_string(config.join("user-dirs.dirs"))
        .ok()
        .and_then(|dirs| download_dir(&dirs, &home))
        .unwrap_or_else(|| home.join("Downloads"))
}

/// `XDG_DOWNLOAD_DIR` in `user-dirs.dirs`: absolute, or under `$HOME`.
fn download_dir(dirs: &str, home: &Path) -> Option<PathBuf> {
    let value = dirs
        .lines()
        .find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?
        .trim_matches('"');
    match value.strip_prefix("$HOME") {
        Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
        None => Some(PathBuf::from(value)).filter(|p| p.is_absolute()),
    }
}

/// Move `from` into `folder` as `name`, or `name(1)`, `name(2)`… if
/// taken; where it went. Failed, `from` stays. Both are to be on one
/// filesystem.
pub(crate) fn move_to(folder: &Path, from: &Path, name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let to = reserve(folder, name)?;
    if let Err(e) = fs::rename(from, &to) {
        let _ = fs::remove_file(&to);
        return Err(e);
    }
    Ok(to)
}

/// An empty file made under the first free name, so nothing else takes
/// it before the move.
fn reserve(folder: &Path, name: &str) -> io::Result<PathBuf> {
    let mut n = 0;
    loop {
        let path = folder.join(numbered(name, n));
        match File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// `photo.jpg`, then `photo(1).jpg`, `photo(2).jpg`… `.tar` stays with
/// the extension after it: `backup(1).tar.gz`.
fn numbered(name: &str, n: u32) -> String {
    if n == 0 {
        return name.to_owned();
    }
    let dot = match name.rfind('.') {
        Some(dot) if name[..dot].ends_with(".tar") => dot - ".tar".len(),
        Some(dot) => dot,
        None => 0,
    };
    // A name that starts at its dot has no extension.
    let (stem, extension) = name.split_at(if dot == 0 { name.len() } else { dot });
    format!("{stem}({n}){extension}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_goes_before_the_extension() {
        assert_eq!(numbered("photo.jpg", 0), "photo.jpg");
        assert_eq!(numbered("photo.jpg", 2), "photo(2).jpg");
        assert_eq!(numbered("README", 1), "README(1)");
        assert_eq!(numbered(".bashrc", 1), ".bashrc(1)");
        assert_eq!(numbered("backup.tar.gz", 1), "backup(1).tar.gz");
        assert_eq!(numbered("backup.tar", 1), "backup(1).tar");
        assert_eq!(numbered("my.photo.jpg", 1), "my.photo(1).jpg");
    }

    #[test]
    fn the_download_folder_is_the_users() {
        let home = Path::new("/home/me");
        let dir = |line: &str| download_dir(line, home);
        assert_eq!(
            dir("# a comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Got\"\n"),
            Some("/home/me/Got".into())
        );
        assert_eq!(dir("XDG_DOWNLOAD_DIR=\"/data/dl\""), Some("/data/dl".into()));
        assert_eq!(dir("XDG_DOWNLOAD_DIR=\"dl\""), None);
        assert_eq!(dir("#XDG_DOWNLOAD_DIR=\"$HOME/Got\""), None);
        assert_eq!(dir(""), None);
    }

    #[test]
    fn a_move_never_overwrites() {
        let root = std::env::temp_dir().join(format!("obex-save-{}", std::process::id()));
        let downloads = root.join("Downloads");
        fs::create_dir_all(&root).unwrap();
        let from = root.join("1-a.txt");
        for (text, name) in [("one", "a.txt"), ("two", "a(1).txt"), ("three", "a(2).txt")] {
            fs::write(&from, text).unwrap();
            assert_eq!(
                move_to(&downloads, &from, "a.txt").unwrap(),
                downloads.join(name)
            );
            assert!(!from.exists());
        }
        assert_eq!(fs::read_to_string(downloads.join("a.txt")).unwrap(), "one");
        assert_eq!(fs::read_to_string(downloads.join("a(1).txt")).unwrap(), "two");
        // Nothing to move leaves nothing behind.
        assert!(move_to(&downloads, &from, "b.txt").is_err());
        assert!(!downloads.join("b.txt").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
