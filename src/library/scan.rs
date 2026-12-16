//! Looking through the song folders. A song is any `.txt` that looks like
//! UltraStar. A file whose size and change time match the cache isn't read
//! again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use tracing::{debug, warn};

use super::LibrarySong;
use super::files::{Lookup, find_file};
use crate::audio::Role;
use crate::play::tracks_for_song;
use crate::search;
use crate::song::identity::identity;
use crate::song::{self, timing};

pub struct Scanned {
    pub songs: Vec<LibrarySong>,
}

/// Every song below `folders`. Cached songs under a folder that can't be
/// read right now (a network drive not mounted) are kept: they come back
/// when it does.
pub fn scan(folders: &[PathBuf], cached: &[LibrarySong]) -> Scanned {
    let by_path: HashMap<&Path, &LibrarySong> =
        cached.iter().map(|s| (s.path.as_path(), s)).collect();
    let mut songs = Vec::new();
    for folder in folders {
        if std::fs::read_dir(folder).is_err() {
            warn!("can't read the song folder {}", folder.display());
            songs.extend(
                cached
                    .iter()
                    .filter(|s| s.path.starts_with(folder))
                    .cloned(),
            );
            continue;
        }
        let mut found = Vec::new();
        find_text_files(folder, &mut found);
        found.sort();
        for path in found {
            let Some((size, mtime)) = stamp(&path) else {
                continue;
            };
            if let Some(old) = by_path.get(path.as_path())
                && old.file_size == size
                && old.file_mtime_ms == mtime
            {
                songs.push((*old).clone());
                continue;
            }
            match read_song(&path, size, mtime) {
                Ok(Some(song)) => songs.push(song),
                Ok(None) => {}
                Err(reason) => warn!("{}: {reason}", path.display()),
            }
        }
    }
    // The same file reached through two folders counts once.
    songs.sort_by(|a, b| a.path.cmp(&b.path));
    songs.dedup_by(|a, b| a.path == b.path);
    Scanned { songs }
}

/// A file's size and change time (ms), to tell when it changed.
pub fn stamp(path: &Path) -> Option<(u64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    Some((meta.len(), mtime))
}

/// Reads one song's headers. `Ok(None)` for a `.txt` that isn't a song.
pub fn read_song(path: &Path, size: u64, mtime: i64) -> Result<Option<LibrarySong>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("could not read the file: {e}"))?;
    if !song::looks_like_ultrastar(&bytes) {
        return Ok(None);
    }
    let parsed = song::parse(&bytes).map_err(|rejected| format!("skipped: {rejected}"))?;
    let song = parsed.song;
    let folder = path.parent().unwrap_or(Path::new("."));
    let find = |name: &Option<String>| match name.as_deref().map(|n| find_file(folder, n)) {
        Some(Lookup::Found(path)) => Some(path),
        _ => None,
    };
    let audio = tracks_for_song(folder, &song)
        .ok()
        .and_then(|tracks| tracks.into_iter().find(|t| t.role == Role::Music))
        .map(|t| t.path);
    if audio.is_none() {
        return Err("skipped: no sound file found".to_owned());
    }
    let folder_name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    debug!("read {}", path.display());
    Ok(Some(LibrarySong {
        hash: identity(&song),
        path: path.to_path_buf(),
        reading: search::reading_from_folder(&folder_name, &song.title),
        year: song.year,
        genre: song.genre.clone(),
        language: song.language.clone(),
        edition: song.edition.clone(),
        tags: song.tags.clone(),
        duet: song.is_duet(),
        audio,
        has_video: find(&song.video).is_some(),
        cover: find(&song.cover),
        preview_s: timing::preview_start_s(&song, None),
        title: song.title,
        artist: song.artist,
        file_size: size,
        file_mtime_ms: mtime,
    }))
}

/// All `.txt` files below `folder`, following no links out of it.
pub fn find_text_files(folder: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            find_text_files(&path, found);
        } else if kind.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
        {
            found.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A song folder in the temp dir, removed afterwards.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir()
                .join(format!("karaoke-star-scan-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("temp folder");
            Folder(path)
        }

        fn song(&self, folder: &str, title: &str) -> PathBuf {
            let dir = self.0.join(folder);
            std::fs::create_dir_all(&dir).expect("song folder");
            std::fs::write(dir.join("a.mp3"), b"not really audio").expect("audio");
            let text = format!(
                "#TITLE:{title}\n#ARTIST:Someone\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n: 0 4 0 la\nE\n"
            );
            let path = dir.join("song.txt");
            std::fs::write(&path, text).expect("song");
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn finds_songs_and_skips_other_text() {
        let root = Folder::new("finds");
        root.song("ABBA - SOS", "SOS");
        root.song("deep/er/Queen - Bicycle", "Bicycle");
        std::fs::write(root.0.join("readme.txt"), "not a song").expect("readme");
        let scanned = scan(std::slice::from_ref(&root.0), &[]);
        let titles: Vec<&str> = scanned.songs.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["SOS", "Bicycle"]);
        assert!(scanned.songs[0].audio.is_some());
        assert!(!scanned.songs[0].has_video);
    }

    #[test]
    fn unchanged_files_come_from_the_cache() {
        let root = Folder::new("cache");
        let path = root.song("A - B", "Fresh");
        let (size, mtime) = stamp(&path).expect("stamp");
        let mut cached = read_song(&path, size, mtime)
            .expect("reads")
            .expect("a song");
        cached.title = "From the cache".to_owned();
        let scanned = scan(std::slice::from_ref(&root.0), &[cached.clone()]);
        assert_eq!(scanned.songs[0].title, "From the cache");
        // A different size means the file changed: read it again.
        cached.file_size += 1;
        let scanned = scan(std::slice::from_ref(&root.0), &[cached]);
        assert_eq!(scanned.songs[0].title, "Fresh");
    }

    #[test]
    fn a_missing_folder_keeps_its_cached_songs() {
        let root = Folder::new("gone");
        let path = root.song("A - B", "Kept");
        let (size, mtime) = stamp(&path).expect("stamp");
        let cached = read_song(&path, size, mtime)
            .expect("reads")
            .expect("a song");
        let gone = root.0.clone();
        drop(root);
        let scanned = scan(&[gone], &[cached]);
        assert_eq!(scanned.songs.len(), 1);
    }

    #[test]
    fn a_song_without_sound_is_skipped() {
        let root = Folder::new("silent");
        let path = root.song("A - B", "Silent");
        std::fs::remove_file(path.with_file_name("a.mp3")).expect("remove");
        assert_eq!(scan(std::slice::from_ref(&root.0), &[]).songs.len(), 0);
    }
}
