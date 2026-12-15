//! The store thread: writes profiles, performances and the line-up, so the
//! main thread never waits on the disk (rule 4). The main thread keeps its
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

pub enum Write {
    Profile(Profile),
    Performance(Performance),
    Lineup([Option<Seat>; 4]),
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
                let mut db = match Database::open(&database) {
                    Ok(db) => db,
                    Err(error) => {
                        warn!("scores can't be saved: {error:#}");
                        return;
                    }
                };
                for write in writes {
                    let done = match &write {
                        Write::Profile(p) => db.save_profile(p, now()),
                        Write::Performance(p) => db.add_performance(p),
                        Write::Lineup(l) => db.save_lineup(l),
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
            // Dropping waits for the thread.
        }
        let saved = Database::open(&path)
            .and_then(|db| db.records())
            .expect("reads");
        assert_eq!(saved.profiles, [mika]);
        assert_eq!(saved.performances.len(), 1);
        assert_eq!(saved.performances[0].score, 1234);
        assert_eq!(saved.lineup[0], Some(Seat::Profile(1)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
