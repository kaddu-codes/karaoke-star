//! The database: SQLite in `~/.local/share/karaoke-star/`. SPEC section 10.
//! Migrations count up with `PRAGMA user_version`. For now it holds the
//! song cache, profiles, their performances and the last line-up.
//!
//! Two threads open it: the library thread (songs) and the store writer
//! (everything else). WAL lets them work side by side.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{Connection, params};

use crate::audio::loudness::Loudness;
use crate::library::LibrarySong;
use crate::library::beats::Analysis;
use crate::scoring::{Difficulty, Outcome};
use crate::store::records::{Avatar, Performance, Profile, Records, Seat};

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
    // 2: profiles, performances, the last line-up.
    "CREATE TABLE profiles (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        avatar TEXT NOT NULL,
        difficulty INTEGER NOT NULL,
        created_at INTEGER NOT NULL
    );
    CREATE TABLE performances (
        id INTEGER PRIMARY KEY,
        profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
        song_hash TEXT NOT NULL,
        score INTEGER NOT NULL,
        difficulty INTEGER NOT NULL,
        voice INTEGER NOT NULL,
        players INTEGER NOT NULL,
        notes_hit INTEGER NOT NULL,
        notes_total INTEGER NOT NULL,
        golden_hit INTEGER NOT NULL,
        golden_total INTEGER NOT NULL,
        lines_perfect INTEGER NOT NULL,
        lines_total INTEGER NOT NULL,
        sung_at INTEGER NOT NULL
    );
    CREATE INDEX performances_song ON performances(song_hash);
    CREATE TABLE lineup (
        slot INTEGER PRIMARY KEY,
        seat TEXT NOT NULL
    );",
    // 3: corrections to songs, kept here as song folders are never written.
    "CREATE TABLE song_overrides (
        song_hash TEXT PRIMARY KEY,
        lyric_offset_ms INTEGER NOT NULL DEFAULT 0
    );",
    // 4: each audio file's beats, found once (`audio::beats::track`), as
    // little-endian f32 seconds; empty: no clear beat.
    "CREATE TABLE beats (
        audio TEXT PRIMARY KEY,
        file_size INTEGER NOT NULL,
        file_mtime INTEGER NOT NULL,
        beats BLOB NOT NULL
    );",
    // 5: and its loudness (`audio::loudness`), LUFS, NULL when silent, and
    // its loudest sample. Every file is analysed again for it.
    "DELETE FROM beats;
    ALTER TABLE beats ADD COLUMN loudness REAL;
    ALTER TABLE beats ADD COLUMN peak REAL NOT NULL DEFAULT 0;",
];

/// An audio file, its size and change time (ms), and what was found in it.
pub type StoredAnalysis = (PathBuf, (u64, i64), Analysis);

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
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        // WAL for two threads; NORMAL is safe with WAL and much faster.
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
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

    /// Every audio file analysed so far, with the file's size and change
    /// time when it was.
    pub fn analyses(&self) -> Result<Vec<StoredAnalysis>> {
        let mut statement = self
            .connection
            .prepare("SELECT audio, file_size, file_mtime, beats, loudness, peak FROM beats")?;
        let rows = statement.query_map([], |row| {
            let path: String = row.get(0)?;
            let size: i64 = row.get(1)?;
            let mtime: i64 = row.get(2)?;
            let blob: Vec<u8> = row.get(3)?;
            let lufs: Option<f64> = row.get(4)?;
            let peak: f64 = row.get(5)?;
            Ok((
                PathBuf::from(path),
                (size.max(0) as u64, mtime),
                blob,
                lufs,
                peak,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (path, stamp, blob, lufs, peak) = row?;
            let beats: Vec<f32> = blob
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            let loudness = lufs.map(|lufs| Loudness {
                lufs: lufs as f32,
                peak: peak as f32,
            });
            let analysis = Analysis {
                beats: beats.into(),
                loudness,
            };
            out.push((path, stamp, analysis));
        }
        Ok(out)
    }

    /// Keeps what was found in the audio file at `audio`, as it is now
    /// (`stamp`).
    pub fn save_analysis(
        &self,
        audio: &Path,
        (size, mtime): (u64, i64),
        found: &Analysis,
    ) -> Result<()> {
        let blob: Vec<u8> = found.beats.iter().flat_map(|b| b.to_le_bytes()).collect();
        self.connection
            .execute(
                "INSERT OR REPLACE INTO beats VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    audio.to_string_lossy(),
                    size.min(i64::MAX as u64) as i64,
                    mtime,
                    blob,
                    found.loudness.map(|l| f64::from(l.lufs)),
                    found.loudness.map_or(0.0, |l| f64::from(l.peak)),
                ],
            )
            .context("could not save the beats and loudness")?;
        Ok(())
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

/// Brings the database up to date. In one exclusive transaction, so a
/// second thread opening it at the same moment waits and then finds it
/// done.
fn migrate(connection: &mut Connection) -> Result<()> {
    let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Exclusive)?;
    let version: usize =
        tx.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))? as usize;
    if version > MIGRATIONS.len() {
        anyhow::bail!(
            "the database is from a newer version of the app ({version}); not touching it"
        );
    }
    for (number, step) in MIGRATIONS.iter().enumerate().skip(version) {
        tx.execute_batch(step)
            .with_context(|| format!("database migration {} failed", number + 1))?;
    }
    tx.pragma_update(None, "user_version", MIGRATIONS.len() as i64)?;
    tx.commit()?;
    Ok(())
}

fn difficulty_code(d: Difficulty) -> i64 {
    match d {
        Difficulty::Easy => 0,
        Difficulty::Medium => 1,
        Difficulty::Hard => 2,
    }
}

fn difficulty_of(code: i64) -> Difficulty {
    match code {
        0 => Difficulty::Easy,
        2 => Difficulty::Hard,
        _ => Difficulty::Medium,
    }
}

fn count(n: u32) -> i64 {
    i64::from(n)
}

fn uncount(n: i64) -> u32 {
    n.clamp(0, i64::from(u32::MAX)) as u32
}

impl Database {
    /// Profiles, performances and the last line-up.
    pub fn records(&self) -> Result<Records> {
        let mut records = Records::default();
        let mut statement = self
            .connection
            .prepare("SELECT id, name, avatar, difficulty FROM profiles ORDER BY id")?;
        let rows = statement.query_map([], |row| {
            Ok(Profile {
                id: row.get(0)?,
                name: row.get(1)?,
                avatar: Avatar::from_code(&row.get::<_, String>(2)?),
                difficulty: difficulty_of(row.get(3)?),
            })
        })?;
        records.profiles = rows.collect::<rusqlite::Result<_>>()?;

        let mut statement = self.connection.prepare(
            "SELECT profile_id, song_hash, score, difficulty, voice, players, notes_hit,
                    notes_total, golden_hit, golden_total, lines_perfect, lines_total, sung_at
             FROM performances ORDER BY sung_at, id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Performance {
                profile_id: row.get(0)?,
                song_hash: row.get(1)?,
                score: uncount(row.get(2)?),
                difficulty: difficulty_of(row.get(3)?),
                voice: row.get::<_, i64>(4)?.max(0) as usize,
                players: row.get::<_, i64>(5)?.max(0) as usize,
                outcome: Outcome {
                    total: uncount(row.get(2)?),
                    notes_hit: uncount(row.get(6)?),
                    notes_total: uncount(row.get(7)?),
                    golden_hit: uncount(row.get(8)?),
                    golden_total: uncount(row.get(9)?),
                    lines_perfect: uncount(row.get(10)?),
                    lines_total: uncount(row.get(11)?),
                    ..Outcome::default()
                },
                sung_at: row.get(12)?,
            })
        })?;
        records.performances = rows.collect::<rusqlite::Result<_>>()?;

        let mut statement = self.connection.prepare("SELECT slot, seat FROM lineup")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (slot, seat) = row?;
            if let Some(place) = records.lineup.get_mut(slot.max(0) as usize) {
                *place = Seat::from_code(&seat);
            }
        }

        let mut statement = self
            .connection
            .prepare("SELECT song_hash, lyric_offset_ms FROM song_overrides")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (hash, ms) = row?;
            if ms != 0 {
                records
                    .lyric_offsets
                    .insert(hash, ms.clamp(-60_000, 60_000) as i32);
            }
        }
        Ok(records)
    }

    /// Adds a profile, or changes it if its id is there already.
    pub fn save_profile(&self, profile: &Profile, now: i64) -> Result<()> {
        self.connection.execute(
            "INSERT INTO profiles (id, name, avatar, difficulty, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name, avatar = excluded.avatar, difficulty = excluded.difficulty",
            params![
                profile.id,
                profile.name,
                profile.avatar.code(),
                difficulty_code(profile.difficulty),
                now
            ],
        )?;
        Ok(())
    }

    pub fn add_performance(&self, p: &Performance) -> Result<()> {
        let o = &p.outcome;
        self.connection.execute(
            "INSERT INTO performances (profile_id, song_hash, score, difficulty, voice, players,
                notes_hit, notes_total, golden_hit, golden_total, lines_perfect, lines_total,
                sung_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                p.profile_id,
                p.song_hash,
                count(p.score),
                difficulty_code(p.difficulty),
                p.voice as i64,
                p.players as i64,
                count(o.notes_hit),
                count(o.notes_total),
                count(o.golden_hit),
                count(o.golden_total),
                count(o.lines_perfect),
                count(o.lines_total),
                p.sung_at
            ],
        )?;
        Ok(())
    }

    /// Deletes a profile; its performances go with it (`ON DELETE
    /// CASCADE`), and so does its place in the line-up.
    pub fn delete_profile(&mut self, id: i64) -> Result<()> {
        let tx = self.connection.transaction()?;
        tx.execute("DELETE FROM profiles WHERE id = ?1", params![id])?;
        tx.execute(
            "DELETE FROM lineup WHERE seat = ?1",
            params![Seat::Profile(id).code()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// A song's lyric timing, in ms: positive shows the notes later.
    pub fn save_lyric_offset(&self, song_hash: &str, ms: i32) -> Result<()> {
        self.connection.execute(
            "INSERT INTO song_overrides (song_hash, lyric_offset_ms) VALUES (?1, ?2)
             ON CONFLICT(song_hash) DO UPDATE SET lyric_offset_ms = excluded.lyric_offset_ms",
            params![song_hash, i64::from(ms)],
        )?;
        Ok(())
    }

    pub fn save_lineup(&mut self, lineup: &[Option<Seat>; 4]) -> Result<()> {
        let tx = self.connection.transaction()?;
        tx.execute("DELETE FROM lineup", [])?;
        for (slot, seat) in lineup.iter().enumerate() {
            if let Some(seat) = seat {
                tx.execute(
                    "INSERT INTO lineup (slot, seat) VALUES (?1, ?2)",
                    params![slot as i64, seat.code()],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }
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
    fn records_round_trip() {
        let mut db = Database::in_memory().expect("opens");
        let mut records = Records::default();
        let mika = records.new_profile("Mika", 8);
        db.save_profile(&mika, 1).expect("saves");
        let mut harder = mika.clone();
        harder.difficulty = Difficulty::Hard;
        db.save_profile(&harder, 2).expect("changes");
        let performance = Performance {
            profile_id: mika.id,
            song_hash: "abc".to_owned(),
            score: 8460,
            difficulty: Difficulty::Hard,
            voice: 1,
            players: 2,
            outcome: Outcome {
                total: 8460,
                notes_hit: 40,
                notes_total: 50,
                golden_hit: 3,
                golden_total: 4,
                lines_perfect: 5,
                lines_total: 9,
                ..Outcome::default()
            },
            sung_at: 1_800_000_000,
        };
        db.add_performance(&performance).expect("adds");
        let lineup = [
            Some(Seat::Profile(mika.id)),
            Some(Seat::Guest),
            None,
            Some(Seat::Out),
        ];
        db.save_lineup(&lineup).expect("saves");
        db.save_lyric_offset("abc", 50).expect("saves");
        db.save_lyric_offset("abc", -75).expect("changes");
        db.save_lyric_offset("zero", 0).expect("saves");
        records.lyric_offsets.insert("abc".to_owned(), -75);
        // A second profile, deleted with its score and seat.
        let jo = Profile {
            id: 9,
            name: "Jo".to_owned(),
            avatar: Avatar::File(PathBuf::from("/pictures/jo.png")),
            difficulty: Difficulty::Easy,
        };
        db.save_profile(&jo, 3).expect("saves");
        let mut theirs = performance.clone();
        theirs.profile_id = 9;
        db.add_performance(&theirs).expect("adds");
        db.save_lineup(&[
            Some(Seat::Profile(mika.id)),
            Some(Seat::Guest),
            None,
            Some(Seat::Profile(9)),
        ])
        .expect("saves");
        assert_eq!(db.records().expect("reads").profiles[1], jo);
        db.delete_profile(9).expect("deletes");
        let lineup = [Some(Seat::Profile(mika.id)), Some(Seat::Guest), None, None];
        records.profiles.push(harder);
        records.performances.push(performance);
        records.lineup = lineup;
        assert_eq!(db.records().expect("reads"), records);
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

    #[test]
    fn analyses_are_kept_by_file() {
        let db = Database::in_memory().unwrap();
        let path = Path::new("/songs/a.mp3");
        let found = |beats: &[f32], loudness| Analysis {
            beats: beats.into(),
            loudness,
        };
        db.save_analysis(path, (10, 20), &found(&[0.5, 1.0, 1.5], None))
            .unwrap();
        db.save_analysis(Path::new("/songs/b.mp3"), (1, 2), &found(&[], None))
            .unwrap();
        let loud = Some(Loudness {
            lufs: -9.5,
            peak: 0.75,
        });
        db.save_analysis(path, (11, 21), &found(&[0.25], loud))
            .unwrap();
        let mut all = db.analyses().unwrap();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], (path.to_path_buf(), (11, 21), found(&[0.25], loud)));
        assert_eq!(all[1].2, Analysis::default());
    }
}
