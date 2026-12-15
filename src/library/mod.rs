//! The song library: finding songs in the song folders, the cache of their
//! headers, and cover thumbnails. SPEC section 9.
//!
//! `start` runs on a worker thread (rule 4): it sends the cached list at
//! once, then looks for changes and sends the list again. Song folders are
//! only read (rule 2).

pub mod files;
pub mod scan;
pub mod thumbs;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use tracing::{info, warn};

use crate::search::{self, Fields, Searchable, SortKey};
use crate::store::db::Database;

/// What the song list needs to know about one song, without its notes.
#[derive(Debug, Clone, PartialEq)]
pub struct LibrarySong {
    /// `song::identity::identity`: stays when the folder is renamed.
    pub hash: String,
    /// The `.txt` file.
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub language: Option<String>,
    pub edition: Option<String>,
    pub tags: Option<String>,
    pub duet: bool,
    /// The file the preview plays: the music, or the video's sound.
    pub audio: Option<PathBuf>,
    pub has_video: bool,
    pub cover: Option<PathBuf>,
    /// Where the preview starts, in seconds.
    pub preview_s: f64,
    /// A reading for a Japanese title with kanji (SPEC section 9).
    pub reading: Option<String>,
    /// The `.txt` file's size and change time, to tell when to read it again.
    pub file_size: u64,
    pub file_mtime_ms: i64,
}

impl LibrarySong {
    pub fn searchable(&self) -> Searchable {
        Searchable::new(Fields {
            title: &self.title,
            artist: &self.artist,
            reading: self.reading.as_deref(),
            year: self.year,
            genre: self.genre.as_deref(),
            language: self.language.as_deref(),
            edition: self.edition.as_deref(),
            tags: self.tags.as_deref(),
            duet: self.duet,
        })
    }

    pub fn sort_key(&self) -> SortKey {
        search::sort_key(&self.title, self.reading.as_deref())
    }
}

/// What the library thread sends.
#[derive(Debug)]
pub enum LibraryEvent {
    /// Profiles, scores and the last line-up, read before the songs.
    Records(Box<crate::store::records::Records>),
    /// The songs as the cache last knew them: shown at once.
    Cached(Vec<LibrarySong>),
    /// The songs after looking through the folders.
    Scanned(Vec<LibrarySong>),
}

/// Starts the library thread. A database or folder that can't be read is
/// logged; the list is then just shorter (rule 5).
pub fn start(folders: Vec<PathBuf>, database: PathBuf) -> Receiver<LibraryEvent> {
    let (sender, receiver) = channel();
    let spawned = std::thread::Builder::new()
        .name("library".into())
        .spawn(move || run(&folders, &database, &sender));
    if let Err(error) = spawned {
        warn!("could not start the library thread: {error}");
    }
    receiver
}

fn run(folders: &[PathBuf], database: &std::path::Path, sender: &Sender<LibraryEvent>) {
    let started = std::time::Instant::now();
    let mut db = match Database::open(database) {
        Ok(db) => Some(db),
        Err(error) => {
            warn!("song cache unavailable: {error:#}");
            None
        }
    };
    let records = db
        .as_ref()
        .map(|db| {
            db.records().unwrap_or_else(|error| {
                warn!("could not read the scores: {error:#}");
                Default::default()
            })
        })
        .unwrap_or_default();
    if sender
        .send(LibraryEvent::Records(Box::new(records)))
        .is_err()
    {
        return;
    }
    let cached = db
        .as_ref()
        .map(|db| {
            db.songs().unwrap_or_else(|error| {
                warn!("could not read the song cache: {error:#}");
                Vec::new()
            })
        })
        .unwrap_or_default();
    info!(
        "{} songs from the cache in {:.0} ms",
        cached.len(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    if sender.send(LibraryEvent::Cached(cached.clone())).is_err() {
        return;
    }
    let scanned = scan::scan(folders, &cached);
    info!(
        "{} songs after looking through {} folders, {:.1} s",
        scanned.songs.len(),
        folders.len(),
        started.elapsed().as_secs_f64()
    );
    if let Some(db) = &mut db
        && let Err(error) = db.save_songs(&scanned.songs)
    {
        warn!("could not save the song cache: {error:#}");
    }
    let _ = sender.send(LibraryEvent::Scanned(scanned.songs));
}
