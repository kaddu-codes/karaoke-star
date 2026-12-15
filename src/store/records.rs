//! Profiles and their performances, kept in memory: loaded once at start,
//! then changed here and written by the store thread (`writer.rs`), so the
//! main thread never waits on the disk (rule 4). SPEC sections 7 and 10.
//! Pure.

use std::collections::HashMap;

use crate::scoring::{Difficulty, Outcome};

pub type ProfileId = i64;

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub id: ProfileId,
    pub name: String,
    /// A built-in picture's number (`avatars::AVATARS`). Own pictures come
    /// with the settings screen (milestone 10b).
    pub avatar: usize,
    pub difficulty: Difficulty,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Performance {
    pub profile_id: ProfileId,
    pub song_hash: String,
    pub score: u32,
    pub difficulty: Difficulty,
    /// The voice sung: 0 for part 1.
    pub voice: usize,
    /// How many sang together.
    pub players: usize,
    pub outcome: Outcome,
    /// Seconds since 1970.
    pub sung_at: i64,
}

/// Who sang in each slot last time, to preselect it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seat {
    Profile(ProfileId),
    Guest,
    Out,
}

impl Seat {
    /// As stored in the database.
    pub fn code(self) -> String {
        match self {
            Seat::Profile(id) => id.to_string(),
            Seat::Guest => "guest".to_owned(),
            Seat::Out => "out".to_owned(),
        }
    }

    pub fn from_code(code: &str) -> Option<Seat> {
        match code {
            "guest" => Some(Seat::Guest),
            "out" => Some(Seat::Out),
            id => id.parse().ok().map(Seat::Profile),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Records {
    pub profiles: Vec<Profile>,
    /// Oldest first.
    pub performances: Vec<Performance>,
    /// The last line-up, by slot.
    pub lineup: [Option<Seat>; 4],
    /// Lyric timing by song hash, in ms; songs without one are left out.
    pub lyric_offsets: HashMap<String, i32>,
}

/// The best performance on a song by anyone: for the song list.
#[derive(Debug, Clone, PartialEq)]
pub struct SongBest {
    pub score: u32,
    pub difficulty: Difficulty,
    pub name: String,
}

/// SPEC section 7, "Best result for a song": highest difficulty first,
/// then most points. True if `a` beats `b`.
pub fn better(a: (Difficulty, u32), b: (Difficulty, u32)) -> bool {
    (level(a.0), a.1) > (level(b.0), b.1)
}

fn level(difficulty: Difficulty) -> u8 {
    match difficulty {
        Difficulty::Easy => 0,
        Difficulty::Medium => 1,
        Difficulty::Hard => 2,
    }
}

impl Records {
    pub fn profile(&self, id: ProfileId) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// Profiles in name order, as the players screen lists them.
    pub fn profiles_by_name(&self) -> Vec<&Profile> {
        let mut out: Vec<&Profile> = self.profiles.iter().collect();
        out.sort_by_key(|p| p.name.to_lowercase());
        out
    }

    /// Why a new profile can't have this name, if it can't.
    pub fn name_problem(&self, name: &str) -> Option<NameProblem> {
        let name = name.trim();
        if name.is_empty() {
            Some(NameProblem::Empty)
        } else if self
            .profiles
            .iter()
            .any(|p| p.name.to_lowercase() == name.to_lowercase())
        {
            Some(NameProblem::Taken)
        } else {
            None
        }
    }

    /// A new profile with the next free id and a picture nobody has, if
    /// there is one left.
    pub fn new_profile(&self, name: &str, avatar_count: usize) -> Profile {
        let id = self.profiles.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        let taken = |a: usize| self.profiles.iter().filter(|p| p.avatar == a).count();
        let avatar = (0..avatar_count.max(1))
            .min_by_key(|&a| (taken(a), a))
            .unwrap_or(0);
        Profile {
            id,
            name: name.trim().to_owned(),
            avatar,
            difficulty: Difficulty::Medium,
        }
    }

    /// A profile's best on a song.
    pub fn best(&self, profile: ProfileId, song: &str) -> Option<&Performance> {
        self.on_song(song)
            .filter(|p| p.profile_id == profile)
            .fold(None, pick_better)
    }

    /// The best on a song by anyone.
    pub fn record(&self, song: &str) -> Option<&Performance> {
        self.on_song(song).fold(None, pick_better)
    }

    /// The last time a profile sang a song.
    pub fn last(&self, profile: ProfileId, song: &str) -> Option<&Performance> {
        self.on_song(song)
            .filter(|p| p.profile_id == profile)
            .max_by_key(|p| p.sung_at)
    }

    /// Every song's best, by song hash, with the name of who sang it.
    pub fn song_bests(&self) -> HashMap<String, SongBest> {
        let mut best: HashMap<&str, &Performance> = HashMap::new();
        for p in &self.performances {
            let entry = best.entry(&p.song_hash).or_insert(p);
            if better((p.difficulty, p.score), (entry.difficulty, entry.score)) {
                *entry = p;
            }
        }
        best.into_iter()
            .map(|(hash, p)| {
                let name = self
                    .profile(p.profile_id)
                    .map(|x| x.name.clone())
                    .unwrap_or_default();
                (
                    hash.to_owned(),
                    SongBest {
                        score: p.score,
                        difficulty: p.difficulty,
                        name,
                    },
                )
            })
            .collect()
    }

    /// Everything sung of one song. (The song name is copied so the
    /// results borrow only `self`.)
    fn on_song(&self, song: &str) -> impl Iterator<Item = &Performance> {
        let song = song.to_owned();
        self.performances
            .iter()
            .filter(move |p| p.song_hash == song)
    }
}

fn pick_better<'a>(best: Option<&'a Performance>, p: &'a Performance) -> Option<&'a Performance> {
    match best {
        Some(b) if !better((p.difficulty, p.score), (b.difficulty, b.score)) => Some(b),
        _ => Some(p),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameProblem {
    Empty,
    Taken,
}

/// What a finished song means for one profile player, worked out before
/// it is saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct News {
    /// Better than their best before on this song (not the first time).
    pub personal_best: bool,
    /// Better than anyone before on this song.
    pub song_record: bool,
    /// Points more than last time on this song.
    pub improved_by: Option<u32>,
}

/// The news for a performance, from the records before it is added.
pub fn news(records: &Records, p: &Performance) -> News {
    let beats = |other: Option<&Performance>| {
        other.is_some_and(|o| better((p.difficulty, p.score), (o.difficulty, o.score)))
    };
    let improved_by = records
        .last(p.profile_id, &p.song_hash)
        .and_then(|last| p.score.checked_sub(last.score))
        .filter(|&up| up > 0);
    News {
        personal_best: beats(records.best(p.profile_id, &p.song_hash)),
        song_record: p.score > 0
            && records
                .record(&p.song_hash)
                .is_none_or(|r| better((p.difficulty, p.score), (r.difficulty, r.score))),
        improved_by,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perf(
        profile: ProfileId,
        song: &str,
        score: u32,
        difficulty: Difficulty,
        at: i64,
    ) -> Performance {
        Performance {
            profile_id: profile,
            song_hash: song.to_owned(),
            score,
            difficulty,
            voice: 0,
            players: 1,
            outcome: Outcome::default(),
            sung_at: at,
        }
    }

    fn records() -> Records {
        let mut r = Records::default();
        r.profiles.push(r.new_profile("Mika", 8));
        r.profiles.push(r.new_profile("jo", 8));
        r.performances = vec![
            perf(1, "song", 6000, Difficulty::Medium, 1),
            perf(1, "song", 4000, Difficulty::Hard, 2),
            perf(2, "song", 9000, Difficulty::Easy, 3),
            perf(2, "other", 100, Difficulty::Easy, 4),
        ];
        r
    }

    #[test]
    fn harder_beats_more_points() {
        let r = records();
        assert_eq!(r.best(1, "song").map(|p| p.score), Some(4000));
        assert_eq!(r.record("song").map(|p| p.score), Some(4000));
        let bests = r.song_bests();
        assert_eq!(bests["song"].name, "Mika");
        assert_eq!(bests["other"].score, 100);
        assert_eq!(r.best(2, "nothing"), None);
    }

    #[test]
    fn new_profiles_get_free_ids_and_pictures() {
        let r = records();
        assert_eq!(r.profiles[0].id, 1);
        assert_eq!((r.profiles[1].id, r.profiles[1].avatar), (2, 1));
        let third = r.new_profile("  Lena ", 8);
        assert_eq!(
            (third.id, third.avatar, third.name.as_str()),
            (3, 2, "Lena")
        );
        assert_eq!(r.name_problem("JO"), Some(NameProblem::Taken));
        assert_eq!(r.name_problem("  "), Some(NameProblem::Empty));
        assert_eq!(r.name_problem("Sam"), None);
        let names: Vec<&str> = r
            .profiles_by_name()
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names, ["jo", "Mika"]);
    }

    #[test]
    fn news_compares_with_what_came_before() {
        let r = records();
        // Mika's last time was 4,000 on Hard.
        let n = news(&r, &perf(1, "song", 4500, Difficulty::Hard, 9));
        assert!(n.personal_best);
        assert!(n.song_record);
        assert_eq!(n.improved_by, Some(500));
        let n = news(&r, &perf(1, "song", 8000, Difficulty::Medium, 9));
        assert_eq!(
            n,
            News {
                personal_best: false,
                song_record: false,
                improved_by: Some(4000)
            }
        );
        // A first time is no personal best, but can be a record.
        let n = news(&r, &perf(2, "new", 10, Difficulty::Easy, 9));
        assert_eq!(
            n,
            News {
                personal_best: false,
                song_record: true,
                improved_by: None
            }
        );
    }

    #[test]
    fn seats_round_trip() {
        for seat in [Seat::Profile(12), Seat::Guest, Seat::Out] {
            assert_eq!(Seat::from_code(&seat.code()), Some(seat));
        }
        assert_eq!(Seat::from_code("?"), None);
    }
}
