//! The database: SQLite in `~/.local/share/karaoke-star/`. SPEC section 10.
//! Migrations count up with `PRAGMA user_version`. For now it holds the
//! song cache; profiles and scores come in milestone 9.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{Connection, params};

use crate::library::LibrarySong;

/// Each step brings the database from the version before it to its own
/// number. Never change a step once released: add a new one.
const MIGRATIONS: &[&str] = &[
    // 1: the song cache.
    "CREATE TABLE songs (
        path TEXT PRIMARY KEY,
        hash TEXT NOT NULL,
        title TEXT NOT NULL,
        artist TEXT NOT NULL,
        year INTEGER,
        genre TEXT,
        language TEXT,
        edition TEXT,
        tags TEXT,
        duet INTEGER NOT NULL,
        audio TEXT,
        has_video INTEGER NOT NULL,
        cover TEXT,
        preview_s REAL NOT NULL,
        reading TEXT,
        file_size INTEGER NOT NULL,
        file_mtime INTEGER NOT NULL
    );
    CREATE INDEX songs_hash ON songs(hash);",
];

pub struct Database {
    connection: Connection,
}

impl Database {
    pub fn open(path: &Path) -> Result<Database> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)
                .with_context(|| format!("could not create {}", folder.display()))?;
        }
        let connection =
            Connection::open(path).with_context(|| format!("could not open {}", path.display()))?;
        Database::with(connection)
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Database> {
        Database::with(Connection::open_in_memory()?)
    }

    fn with(mut connection: Connection) -> Result<Database> {
        migrate(&mut connection)?;
        Ok(Database { connection })
    }

    pub fn songs(&self) -> Result<Vec<LibrarySong>> {
        let mut statement = self.connection.prepare(
            "SELECT path, hash, title, artist, year, genre, language, edition, tags, duet,
                    audio, has_video, cover, preview_s, reading, file_size, file_mtime
             FROM songs ORDER BY path",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(LibrarySong {
                path: PathBuf::from(row.get::<_, String>(0)?),
                hash: row.get(1)?,
                title: row.get(2)?,
                artist: row.get(3)?,
                year: row.get(4)?,
                genre: row.get(5)?,
                language: row.get(6)?,
                edition: row.get(7)?,
                tags: row.get(8)?,
                duet: row.get(9)?,
                audio: row.get::<_, Option<String>>(10)?.map(PathBuf::from),
                has_video: row.get(11)?,
                cover: row.get::<_, Option<String>>(12)?.map(PathBuf::from),
                preview_s: row.get(13)?,
                reading: row.get(14)?,
                file_size: row.get::<_, i64>(15)?.max(0) as u64,
                file_mtime_ms: row.get(16)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .context("the song cache has a broken row")
    }

    /// Replaces the cache with `songs`, all at once.
    pub fn save_songs(&mut self, songs: &[LibrarySong]) -> Result<()> {
        let tx = self.connection.transaction()?;
        tx.execute("DELETE FROM songs", [])?;
        {
            let mut insert = tx.prepare(
                "INSERT OR REPLACE INTO songs VALUES
                 (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            )?;
            let text = |p: &Option<PathBuf>| p.as_ref().map(|p| p.to_string_lossy().into_owned());
            for s in songs {
                insert.execute(params![
                    s.path.to_string_lossy(),
                    s.hash,
                    s.title,
                    s.artist,
                    s.year,
                    s.genre,
                    s.language,
                    s.edition,
                    s.tags,
                    s.duet,
                    text(&s.audio),
                    s.has_video,
                    text(&s.cover),
                    s.preview_s,
                    s.reading,
                    s.file_size.min(i64::MAX as u64) as i64,
                    s.file_mtime_ms,
                ])?;
            }
        }
        tx.commit().context("could not save the song cache")
    }
}

fn migrate(connection: &mut Connection) -> Result<()> {
    let version: usize =
        connection.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))? as usize;
    if version > MIGRATIONS.len() {
        anyhow::bail!(
            "the database is from a newer version of the app ({version}); not touching it"
        );
    }
    for (number, step) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = connection.transaction()?;
        tx.execute_batch(step)
            .with_context(|| format!("database migration {} failed", number + 1))?;
        tx.pragma_update(None, "user_version", (number + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(path: &str, title: &str) -> LibrarySong {
        LibrarySong {
            hash: "0123456789abcdef".to_owned(),
            path: PathBuf::from(path),
            title: title.to_owned(),
            artist: "Ärzte".to_owned(),
            year: Some(1998),
            genre: None,
            language: Some("German".to_owned()),
            edition: None,
            tags: None,
            duet: true,
            audio: Some(PathBuf::from("/songs/a.mp3")),
            has_video: false,
            cover: None,
            preview_s: 42.5,
            reading: None,
            file_size: 1234,
            file_mtime_ms: 1_700_000_000_000,
        }
    }

    #[test]
    fn songs_round_trip_and_are_replaced() {
        let mut db = Database::in_memory().expect("opens");
        let first = vec![
            song("/songs/a.txt", "Junge"),
            song("/songs/b.txt", "Westerland"),
        ];
        db.save_songs(&first).expect("saves");
        assert_eq!(db.songs().expect("reads"), first);
        db.save_songs(&first[..1]).expect("saves");
        assert_eq!(db.songs().expect("reads").len(), 1);
    }

    #[test]
    fn migrations_run_once() {
        let dir = std::env::temp_dir().join(format!("karaoke-star-db-{}", std::process::id()));
        let path = dir.join("test.db");
        let _ = std::fs::remove_dir_all(&dir);
        {
            let mut db = Database::open(&path).expect("creates");
            db.save_songs(&[song("/a.txt", "A")]).expect("saves");
        }
        let db = Database::open(&path).expect("opens again");
        assert_eq!(db.songs().expect("reads").len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
