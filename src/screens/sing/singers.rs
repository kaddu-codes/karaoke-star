//! Who sings in which lane, and the trail each singer leaves. SPEC section
//! 8, "Singing" and "Lanes".
//!
//! Pure: no SDL. The screen feeds in what the mics heard, already turned
//! into song time.

use std::collections::VecDeque;

use super::view::TimedVoice;
use crate::audio::pitch::nearest_octave;

/// One lane: which voice's notes it shows and which player slots sing in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneSpec {
    pub voice: usize,
    pub singers: Vec<usize>,
}

/// The lanes for a song with `voices` parts and `singers` mics (slots
/// 0..singers). SPEC section 8:
///
/// | Singers | Normal song             | Duet                     |
/// |---------|-------------------------|--------------------------|
/// | 0       | one lane per part, to watch                        ||
/// | 1       | one tall lane           | one lane, part 1         |
/// | 2       | two lanes               | one lane per part        |
/// | 3 or 4  | two lanes, two singers each at most (P1+P2, P3+P4)  ||
///
/// Choosing the duet part comes with player selection (milestone 9).
pub fn lanes(voices: usize, singers: usize) -> Vec<LaneSpec> {
    let duet = voices > 1;
    if singers == 0 {
        return (0..voices.clamp(1, 2))
            .map(|voice| LaneSpec {
                voice,
                singers: Vec::new(),
            })
            .collect();
    }
    if singers == 1 {
        return vec![LaneSpec {
            voice: 0,
            singers: vec![0],
        }];
    }
    let singers = singers.min(4);
    let first = singers.div_ceil(2);
    vec![
        LaneSpec {
            voice: 0,
            singers: (0..first).collect(),
        },
        LaneSpec {
            voice: usize::from(duet),
            singers: (first..singers).collect(),
        },
    ]
}

/// How long the trail is: the design shows the last 1.6 s.
pub const TRAIL_S: f64 = 1.6;
/// Points further apart than this are not joined: the singer paused.
const JOIN_S: f64 = 0.05;
/// The marker stays this long after the voice stops, so it doesn't flicker.
const MARKER_HOLD_S: f64 = 0.15;
/// Without a note to compare with, look this far for the nearest one.
const TARGET_SEARCH_S: f64 = 2.0;
/// The voice stays in the octave it is shown in until it is this many
/// semitones from the note. Choosing the nearest octave afresh for every
/// point flips a steady voice by an octave whenever it is about 6 semitones
/// off, which draws a cliff into the trail.
const KEEP_OCTAVE_WITHIN: f64 = 9.0;
/// The trail follows the voice with this time constant, so the small wobble
/// of every voice doesn't make it shake. For display only.
const SMOOTH_S: f64 = 0.035;

/// One point heard, in song time. Pitch in semitones from C4, already moved
/// to the octave nearest the notes; `None` is no voice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrailPoint {
    pub song_s: f64,
    pub pitch: Option<f64>,
    /// The voice was moved to another octave here: the line breaks instead
    /// of drawing a cliff from the point before.
    pub wrapped: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Trail {
    points: VecDeque<TrailPoint>,
    /// Semitones added to the sung pitch (a multiple of 12) while the voice
    /// goes on; `None` once it stops.
    shift: Option<f64>,
}

impl Trail {
    /// Adds what was heard at `song_s`. `midi` is the raw MIDI note. The
    /// octave is chosen to be nearest the note being sung then, else the
    /// nearest note, else the trail's last pitch. While the voice goes on
    /// it keeps its octave unless it gets far from the notes.
    pub fn add(&mut self, song_s: f64, midi: Option<f32>, voice: &TimedVoice) {
        // Out of order (a jump the screen didn't tell us about): start over.
        if self.points.back().is_some_and(|p| p.song_s > song_s) {
            self.clear();
        }
        let before = self.shift;
        let pitch = match midi {
            None => {
                self.shift = None;
                None
            }
            Some(midi) => {
                let sung = f64::from(midi) - 60.0;
                let target = target_pitch(voice, song_s)
                    .or_else(|| self.points.iter().rev().find_map(|p| p.pitch));
                let shift = match (target, self.shift) {
                    (Some(target), Some(kept))
                        if (sung + kept - target).abs() <= KEEP_OCTAVE_WITHIN =>
                    {
                        kept
                    }
                    (Some(target), _) => nearest_octave(sung, target) - sung,
                    (None, kept) => kept.unwrap_or(0.0),
                };
                self.shift = Some(shift);
                Some(sung + shift)
            }
        };
        let wrapped = before.is_some() && self.shift.is_some() && before != self.shift;
        let pitch = pitch.map(|pitch| self.smoothed(song_s, pitch, wrapped));
        self.points.push_back(TrailPoint {
            song_s,
            pitch,
            wrapped,
        });
    }

    /// `pitch` moved part of the way from the point before, if the line
    /// joins that point.
    fn smoothed(&self, song_s: f64, pitch: f64, wrapped: bool) -> f64 {
        let Some(last) = self.points.back() else {
            return pitch;
        };
        let dt = song_s - last.song_s;
        match last.pitch {
            Some(before) if !wrapped && dt <= JOIN_S => {
                before + (1.0 - (-dt / SMOOTH_S).exp()) * (pitch - before)
            }
            _ => pitch,
        }
    }

    /// Drops points older than the trail's length before `now_s`.
    pub fn forget_before(&mut self, now_s: f64) {
        while self
            .points
            .front()
            .is_some_and(|p| p.song_s < now_s - TRAIL_S)
        {
            self.points.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.points.clear();
        self.shift = None;
    }

    /// Pairs of neighbouring voiced points to join with a line, up to
    /// `until_s`.
    pub fn segments(&self, until_s: f64) -> impl Iterator<Item = (TrailPoint, TrailPoint)> + '_ {
        self.points
            .iter()
            .zip(self.points.iter().skip(1))
            .filter(move |(a, b)| joined(a, b) && b.song_s <= until_s)
            .map(|(a, b)| (*a, *b))
    }

    /// Where the trail is at `song_s`, between the points heard around it,
    /// with the voiced point it continues from. Pitch arrives in bursts of a
    /// few steps; asked for a time a little behind the newest, this moves
    /// evenly from frame to frame instead of jumping with each burst. `None`
    /// while no voice is heard.
    pub fn at(&self, song_s: f64) -> Option<(TrailPoint, TrailPoint)> {
        let after = self.points.partition_point(|p| p.song_s <= song_s);
        // The last voiced point at or before `song_s`, if recent: a short
        // silence doesn't hide the marker.
        let (index, from) = self
            .points
            .iter()
            .enumerate()
            .take(after)
            .rev()
            .take_while(|(_, p)| song_s - p.song_s <= MARKER_HOLD_S)
            .find(|(_, p)| p.pitch.is_some())?;
        let before = from.pitch?;
        let pitch = match self.points.get(index + 1) {
            Some(next) if index + 1 == after && joined(from, next) => {
                let share = (song_s - from.song_s) / (next.song_s - from.song_s);
                next.pitch
                    .map_or(before, |next| before + share * (next - before))
            }
            _ => before,
        };
        let here = TrailPoint {
            song_s,
            pitch: Some(pitch),
            wrapped: false,
        };
        Some((*from, here))
    }

    /// When the newest point was heard, in song time.
    pub fn newest_s(&self) -> Option<f64> {
        self.points.back().map(|p| p.song_s)
    }

    /// The latest voiced point, if the voice was heard just now.
    #[cfg(test)]
    pub fn latest(&self) -> Option<TrailPoint> {
        let last = self.points.back()?;
        self.points
            .iter()
            .rev()
            .take_while(|p| last.song_s - p.song_s <= MARKER_HOLD_S)
            .find(|p| p.pitch.is_some())
            .copied()
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}

/// Whether the line runs from `a` to the next point `b`.
fn joined(a: &TrailPoint, b: &TrailPoint) -> bool {
    a.pitch.is_some() && b.pitch.is_some() && !b.wrapped && b.song_s - a.song_s <= JOIN_S
}

/// The pitch to compare with at `song_s`: the note sung then, else the
/// nearest note within a couple of seconds.
fn target_pitch(voice: &TimedVoice, song_s: f64) -> Option<f64> {
    let pitched = voice.notes.iter().filter(|n| n.kind.uses_pitch());
    if let Some(note) = pitched
        .clone()
        .find(|n| n.start_s <= song_s && song_s < n.end_s)
    {
        return Some(f64::from(note.pitch));
    }
    pitched
        .map(|n| {
            let distance = if song_s < n.start_s {
                n.start_s - song_s
            } else {
                song_s - n.end_s
            };
            (distance, n.pitch)
        })
        .filter(|(distance, _)| *distance <= TARGET_SEARCH_S)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, pitch)| f64::from(pitch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song;

    fn voice() -> TimedVoice {
        // #BPM 300: a beat is 0.05 s. Notes at 0-1 s (pitch 7) and 2-3 s
        // (pitch 12), with #GAP 0.
        let text = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n\
                    : 0 20 7 a\n: 40 20 12 b\nE\n";
        let song = song::parse(text.as_bytes()).expect("parses").song;
        TimedVoice::new(&song, &song.voices[0])
    }

    fn slots(lanes: &[LaneSpec]) -> Vec<(usize, Vec<usize>)> {
        lanes.iter().map(|l| (l.voice, l.singers.clone())).collect()
    }

    #[test]
    fn lanes_follow_the_table() {
        assert_eq!(slots(&lanes(1, 0)), [(0, vec![])]);
        assert_eq!(slots(&lanes(2, 0)), [(0, vec![]), (1, vec![])]);
        assert_eq!(slots(&lanes(1, 1)), [(0, vec![0])]);
        assert_eq!(slots(&lanes(2, 1)), [(0, vec![0])]);
        assert_eq!(slots(&lanes(1, 2)), [(0, vec![0]), (0, vec![1])]);
        assert_eq!(slots(&lanes(2, 2)), [(0, vec![0]), (1, vec![1])]);
        assert_eq!(slots(&lanes(1, 3)), [(0, vec![0, 1]), (0, vec![2])]);
        assert_eq!(slots(&lanes(2, 4)), [(0, vec![0, 1]), (1, vec![2, 3])]);
        // Never more than two lanes or four singers.
        assert_eq!(lanes(2, 6).len(), 2);
        assert_eq!(lanes(2, 6)[1].singers, vec![2, 3]);
    }

    #[test]
    fn a_deep_voice_is_shown_at_the_notes_octave() {
        let voice = voice();
        let mut trail = Trail::default();
        // Sings G3 (MIDI 55) during a G4 note (pitch 7 = MIDI 67).
        trail.add(0.5, Some(55.0), &voice);
        assert_eq!(trail.latest().and_then(|p| p.pitch), Some(7.0));
        // A semitone flat stays a semitone flat.
        for i in 1..=30 {
            trail.add(0.5 + f64::from(i) * 0.01, Some(54.0), &voice);
        }
        let pitch = trail.latest().and_then(|p| p.pitch).expect("voiced");
        assert!((pitch - 6.0).abs() < 0.01, "{pitch}");
    }

    #[test]
    fn a_steady_voice_keeps_its_octave_when_the_note_changes() {
        let voice = voice();
        let mut trail = Trail::default();
        // Holds D#4 (pitch 3): 4 below the first note (7), then 9 below the
        // second (12). Nearest octave alone would jump it up to 15.
        for i in 0..=120 {
            trail.add(0.9 + f64::from(i) * 0.01, Some(63.0), &voice);
            assert_eq!(trail.latest().and_then(|p| p.pitch), Some(3.0));
        }
        // After a pause the octave is chosen afresh.
        trail.add(2.11, None, &voice);
        trail.add(2.12, Some(63.0), &voice);
        assert_eq!(trail.latest().and_then(|p| p.pitch), Some(15.0));
    }

    #[test]
    fn a_voice_far_from_the_notes_moves_octave() {
        let voice = voice();
        let mut trail = Trail::default();
        trail.add(0.5, Some(67.0), &voice);
        // 10 semitones below the note: the octave above is nearer.
        trail.add(0.51, Some(57.0), &voice);
        assert_eq!(trail.latest().and_then(|p| p.pitch), Some(9.0));
        // The line breaks there instead of drawing a cliff, then goes on.
        assert_eq!(trail.segments(f64::MAX).count(), 0);
        trail.add(0.52, Some(57.0), &voice);
        assert_eq!(trail.segments(f64::MAX).count(), 1);
    }

    #[test]
    fn small_wobbles_are_smoothed() {
        let voice = voice();
        let mut trail = Trail::default();
        trail.add(0.5, Some(67.0), &voice);
        // One step a semitone up moves the line only part of the way.
        trail.add(0.51, Some(68.0), &voice);
        let pitch = trail.latest().and_then(|p| p.pitch).expect("voiced");
        assert!(pitch > 7.1 && pitch < 7.5, "{pitch}");
    }

    #[test]
    fn the_marker_moves_evenly_between_points() {
        let voice = voice();
        let mut trail = Trail::default();
        for i in 0..=30 {
            trail.add(0.5 + f64::from(i) * 0.01, Some(67.0), &voice);
        }
        for i in 1..=30 {
            trail.add(0.8 + f64::from(i) * 0.01, Some(69.0), &voice);
        }
        // Halfway between two points it is halfway between their pitches.
        let a = trail.points[40].pitch.expect("voiced");
        let b = trail.points[41].pitch.expect("voiced");
        let (from, here) = trail.at(0.905).expect("heard");
        assert_eq!(from.song_s, trail.points[40].song_s);
        let pitch = here.pitch.expect("voiced");
        assert!((pitch - (a + b) / 2.0).abs() < 1e-9, "{pitch}");
        // Past the newest point it stays there for a moment, then goes.
        assert!(trail.at(1.15).is_some());
        assert!(trail.at(1.4).is_none());
        // Segments stop at the asked time.
        assert!(trail.segments(0.905).all(|(_, b)| b.song_s <= 0.905));
    }

    #[test]
    fn between_notes_the_nearest_note_decides() {
        let voice = voice();
        let mut trail = Trail::default();
        // At 1.8 s the next note (pitch 12, at 2 s) is nearest.
        trail.add(1.8, Some(48.0), &voice);
        assert_eq!(trail.latest().and_then(|p| p.pitch), Some(12.0));
    }

    #[test]
    fn pauses_break_the_line_and_hide_the_marker() {
        let voice = voice();
        let mut trail = Trail::default();
        for i in 0..5 {
            trail.add(0.10 + f64::from(i) * 0.01, Some(67.0), &voice);
        }
        assert_eq!(trail.segments(f64::MAX).count(), 4);
        for i in 0..30 {
            trail.add(0.20 + f64::from(i) * 0.01, None, &voice);
        }
        assert_eq!(trail.latest(), None);
        trail.add(0.6, Some(67.0), &voice);
        trail.add(0.61, Some(67.0), &voice);
        assert_eq!(trail.segments(f64::MAX).count(), 5);
    }

    #[test]
    fn old_points_are_forgotten_and_jumps_start_over() {
        let voice = voice();
        let mut trail = Trail::default();
        trail.add(1.0, Some(60.0), &voice);
        trail.add(2.0, Some(60.0), &voice);
        trail.forget_before(3.0);
        assert_eq!(trail.len(), 1);
        trail.add(0.5, Some(60.0), &voice);
        assert_eq!(trail.len(), 1);
    }
}
