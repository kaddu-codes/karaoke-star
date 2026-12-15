//! The store thread: writes profiles, performances, the line-up, lyric
//! timing and the settings file, so the main thread never waits on the disk
//! (rule 4). The main thread keeps its
//! own copy in `Records` and sends each change here as it makes it.
//!
//! A score is sent before the results screen appears (SPEC section 10).
//! It is written a moment later; when the app closes, the thread finishes
//! what was sent before it stops.

use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use tracing::warn;

use super::db::Database;
use super::records::{Performance, Profile, Seat};
use super::settings::Settings;

pub enum Write {
    Profile(Profile),
    Performance(Performance),
    Lineup([Option<Seat>; 4]),
    /// A profile and everything sung with it.
    DeleteProfile(super::records::ProfileId),
    /// A song's hash and its lyric timing in ms.
    LyricOffset(String, i32),
    /// The settings file, and what to write to it.
    Settings(PathBuf, Box<Settings>),
}

pub struct Writer {
    sender: Option<Sender<Write>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    pub fn start(database: PathBuf) -> Writer {
        let (sender, writes) = channel::<Write>();
        let thread = std::thread::Builder::new()
            .name("store".into())
            .spawn(move || {
                // Without the database the settings are still saved.
                let mut db = match Database::open(&database) {
                    Ok(db) => Some(db),
                    Err(error) => {
                        warn!("scores can't be saved: {error:#}");
                        None
                    }
                };
                for write in writes {
                    let done = match (&write, &mut db) {
                        (Write::Settings(path, settings), _) => settings.save(path),
                        (_, None) => Ok(()),
                        (Write::Profile(p), Some(db)) => db.save_profile(p, now()),
                        (Write::Performance(p), Some(db)) => db.add_performance(p),
                        (Write::Lineup(l), Some(db)) => db.save_lineup(l),
                        (Write::DeleteProfile(id), Some(db)) => db.delete_profile(*id),
                        (Write::LyricOffset(hash, ms), Some(db)) => db.save_lyric_offset(hash, *ms),
                    };
                    if let Err(error) = done {
                        warn!("could not save: {error:#}");
                    }
                }
            });
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                warn!("could not start the store thread: {error}");
                None
            }
        };
        Writer {
            sender: Some(sender),
            thread,
        }
    }

    /// A writer that keeps nothing: no home folder.
    pub fn none() -> Writer {
        Writer {
            sender: None,
            thread: None,
        }
    }

    pub fn send(&self, write: Write) {
        if let Some(sender) = &self.sender {
            // The thread is gone only if the database couldn't be opened,
            // which was logged.
            let _ = sender.send(write);
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Closing the channel ends the thread's loop once it has written
        // everything sent.
        self.sender = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Seconds since 1970.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scoring::{Difficulty, Outcome};
    use crate::store::records::Records;

    #[test]
    fn everything_sent_is_written_before_the_thread_stops() {
        let dir = std::env::temp_dir().join(format!("karaoke-star-writer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("test.db");
        let records = Records::default();
        let mika = records.new_profile("Mika", 8);
        {
            let writer = Writer::start(path.clone());
            writer.send(Write::Profile(mika.clone()));
            writer.send(Write::Performance(Performance {
                profile_id: mika.id,
                song_hash: "abc".to_owned(),
                score: 1234,
                difficulty: Difficulty::Easy,
                voice: 0,
                players: 1,
                outcome: Outcome::default(),
                sung_at: 5,
            }));
            writer.send(Write::Lineup([
                Some(Seat::Profile(mika.id)),
                None,
                None,
                None,
            ]));
            writer.send(Write::LyricOffset("abc".to_owned(), 25));
            let mut settings = Settings::default();
            settings.sound.music = 40;
            writer.send(Write::Settings(
                dir.join("settings.toml"),
                Box::new(settings),
            ));
            // Dropping waits for the thread.
        }
        let saved = Database::open(&path)
            .and_then(|db| db.records())
            .expect("reads");
        assert_eq!(saved.profiles, [mika]);
        assert_eq!(saved.performances.len(), 1);
        assert_eq!(saved.performances[0].score, 1234);
        assert_eq!(saved.lineup[0], Some(Seat::Profile(1)));
        assert_eq!(saved.lyric_offsets.get("abc"), Some(&25));
        assert_eq!(Settings::load(&dir.join("settings.toml")).sound.music, 40);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
