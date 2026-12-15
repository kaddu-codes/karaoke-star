//! Finding the files a song names: audio, video, cover and so on.
//! SPEC section 4, "Things real files do". Read-only: song folders are never
//! written to.

use std::path::{Component, Path, PathBuf};

#[derive(Debug, PartialEq)]
pub enum Lookup {
    Found(PathBuf),
    Missing,
    /// An absolute path or one with `..`: ignored, it could point anywhere.
    Unsafe,
}

/// Finds `name` inside `folder`. Tries the exact name, then ignores upper and
/// lower case, because songs made on Windows often don't match the disk.
/// Backslashes are read as folder separators for the same reason.
pub fn find_file(folder: &Path, name: &str) -> Lookup {
    let name = name.trim().replace('\\', "/");
    let relative = Path::new(&name);
    let is_safe = relative
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    // `C:/Music/x.mp3` from Windows is absolute too.
    let has_drive_letter = name.as_bytes().get(1) == Some(&b':');
    if !is_safe || has_drive_letter || name.is_empty() {
        return Lookup::Unsafe;
    }

    let exact = folder.join(relative);
    if exact.is_file() {
        return Lookup::Found(exact);
    }

    // Walk down one folder at a time, matching each part without case.
    let mut current = folder.to_path_buf();
    for part in relative.components() {
        let Component::Normal(part) = part else {
            continue;
        };
        let wanted = part.to_string_lossy().to_lowercase();
        let Ok(entries) = std::fs::read_dir(&current) else {
            return Lookup::Missing;
        };
        let found = entries
            .flatten()
            .find(|entry| entry.file_name().to_string_lossy().to_lowercase() == wanted);
        match found {
            Some(entry) => current = entry.path(),
            None => return Lookup::Missing,
        }
    }
    if current.is_file() {
        Lookup::Found(current)
    } else {
        Lookup::Missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder for one test, removed afterwards.
    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("karaoke-star-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp folder");
            TempFolder(path)
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn exact_and_case_insensitive() {
        let dir = TempFolder::new("case");
        std::fs::create_dir(dir.0.join("Media")).expect("mkdir");
        std::fs::write(dir.0.join("Song.MP3"), b"").expect("write");
        std::fs::write(dir.0.join("Media/Cover.jpg"), b"").expect("write");

        assert_eq!(
            find_file(&dir.0, "Song.MP3"),
            Lookup::Found(dir.0.join("Song.MP3"))
        );
        assert_eq!(
            find_file(&dir.0, "song.mp3"),
            Lookup::Found(dir.0.join("Song.MP3"))
        );
        assert_eq!(
            find_file(&dir.0, "media\\COVER.JPG"),
            Lookup::Found(dir.0.join("Media/Cover.jpg"))
        );
        assert_eq!(find_file(&dir.0, "other.mp3"), Lookup::Missing);
        // A folder is not a file.
        assert_eq!(find_file(&dir.0, "media"), Lookup::Missing);
    }

    #[test]
    fn paths_outside_the_folder_are_refused() {
        let dir = TempFolder::new("unsafe");
        assert_eq!(find_file(&dir.0, "/etc/passwd"), Lookup::Unsafe);
        assert_eq!(find_file(&dir.0, "../x.mp3"), Lookup::Unsafe);
        assert_eq!(find_file(&dir.0, "C:\\Music\\x.mp3"), Lookup::Unsafe);
        assert_eq!(find_file(&dir.0, ""), Lookup::Unsafe);
    }
}
