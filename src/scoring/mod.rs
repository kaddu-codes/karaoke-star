//! Scoring. SPEC section 7.
//!
//! A perfect performance is 10,000 points: 9,000 for notes and 1,000 for
//! lines. Each voice is scored against its own notes. The mic gives a pitch
//! every 10 ms; each such step inside a note is a hit or not, and a note's
//! share of the 9,000 is its weight times the share of its steps hit.
//!
//! A step can be heard again after a rewind: the newer result replaces the
//! older one, so singing a part twice doesn't count twice.
//!
//! The rules follow what UltraStar Deluxe really does (SPEC section 7):
//! its tolerances are on rounded pitches, so they reach half a semitone
//! further than they read, and a rap note is hit by any sound loud enough,
//! with or without a clear pitch.
//!
//! Pure: song time and pitches in, points out. No SDL, no FFmpeg.

pub mod highlights;

use crate::song::timing::beat_to_seconds;
use crate::song::{NoteKind, Song, Voice};

/// A mic result every 10 ms.
pub const STEP_S: f64 = 0.01;
/// The start of a note is not counted while the pitch settles: this long,
/// but at most a quarter of the note.
const SETTLE_S: f64 = 0.06;
/// Nor its end, where singers already move on to the next consonant or
/// breath: this long, but at most a quarter of the note.
const RELEASE_S: f64 = 0.04;
pub const NOTE_POINTS: f64 = 9000.0;
pub const LINE_POINTS: f64 = 1000.0;
/// The fifth star is full at 9,000.
pub const POINTS_PER_STAR: f64 = 1800.0;
/// A note counts as hit in the note list at this share of its steps, and a
/// line is perfect at `PERFECT_LINE`.
pub const NOTE_HIT: f64 = 0.5;
pub const PERFECT_LINE: f64 = 0.9;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Difficulty {
    Easy,
    #[default]
    Medium,
    Hard,
}

impl Difficulty {
    /// How far off a note may be, in semitones, and still hit. UltraStar
    /// Deluxe's 2, 1 and 0 on pitches rounded to whole semitones.
    pub fn tolerance(self) -> f64 {
        match self {
            Difficulty::Easy => 2.5,
            Difficulty::Medium => 1.5,
            Difficulty::Hard => 0.5,
        }
    }

    pub fn parse(text: &str) -> Option<Difficulty> {
        match text.trim().to_lowercase().as_str() {
            "easy" => Some(Difficulty::Easy),
            "medium" => Some(Difficulty::Medium),
            "hard" => Some(Difficulty::Hard),
            _ => None,
        }
    }
}

/// How far a sung pitch is from the note's, ignoring octaves: 0 to 6.
/// Both are MIDI-like semitone numbers on the same scale.
pub fn distance(sung: f64, target: f64) -> f64 {
    let up = (sung - target).rem_euclid(12.0);
    up.min(12.0 - up)
}

/// Whether one step hits a note. `sung` is the pitch, `None` when there
/// was none; `loud` whether there was sound above the mic's sensitivity,
/// which is all a rap note needs: speech often has no clear pitch.
pub fn hits(
    kind: NoteKind,
    sung: Option<f64>,
    loud: bool,
    target: f64,
    difficulty: Difficulty,
) -> bool {
    match kind {
        NoteKind::Freestyle => false,
        NoteKind::Rap | NoteKind::GoldenRap => loud || sung.is_some(),
        NoteKind::Normal | NoteKind::Golden => {
            sung.is_some_and(|sung| distance(sung, target) <= difficulty.tolerance())
        }
    }
}

/// A line's bonus share, 0 to 1, from the share of it hit: in proportion,
/// full from `PERFECT_LINE`.
pub fn line_bonus(line_fraction: f64) -> f64 {
    (line_fraction / PERFECT_LINE).clamp(0.0, 1.0)
}

/// `min(5, score / 1800)`: whole and part stars.
pub fn stars(score: u32) -> f64 {
    (f64::from(score) / POINTS_PER_STAR).min(5.0)
}

fn weight(kind: NoteKind) -> f64 {
    match kind {
        NoteKind::Normal | NoteKind::Rap => 1.0,
        NoteKind::Golden | NoteKind::GoldenRap => 2.0,
        NoteKind::Freestyle => 0.0,
    }
}

/// One note as scoring sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetNote {
    pub start_s: f64,
    pub end_s: f64,
    /// Semitones from C4, as in the file.
    pub pitch: i32,
    pub kind: NoteKind,
    /// The line it belongs to, an index into `Sheet::lines`.
    pub line: usize,
    /// Length in beats times the kind's weight.
    pub weight: f64,
    /// Steps are counted from here (after the settling time) to `counted_to_s`
    /// (before the release).
    counted_from_s: f64,
    counted_to_s: f64,
    steps: usize,
    /// Where this note's steps start in `Score::steps`.
    first_step: usize,
}

impl SheetNote {
    pub fn length_s(&self) -> f64 {
        self.end_s - self.start_s
    }
}

/// One line: its notes, and its lyrics for the highlights.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetLine {
    pub notes: std::ops::Range<usize>,
    pub text: String,
    /// Lines with only freestyle notes don't count.
    pub counts: bool,
}

/// The notes of one voice that count, ready for scoring.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sheet {
    pub notes: Vec<SheetNote>,
    pub lines: Vec<SheetLine>,
    total_weight: f64,
    counted_lines: usize,
    total_steps: usize,
}

impl Sheet {
    /// With `#START` or `#END`, only notes inside the played part count.
    pub fn new(song: &Song, voice: &Voice) -> Sheet {
        let seconds = |beat: i32| beat_to_seconds(song, f64::from(beat));
        let inside = |start_s: f64, end_s: f64| {
            song.start_s.is_none_or(|s| start_s >= s) && song.end_s.is_none_or(|e| end_s <= e)
        };
        let mut notes = Vec::new();
        let mut lines = Vec::new();
        let mut total_steps = 0;
        for line in &voice.lines {
            let first = notes.len();
            let mut text = String::new();
            for note in &line.notes {
                let (start_s, end_s) = (seconds(note.start_beat), seconds(note.end_beat()));
                text.push_str(&note.text);
                if end_s <= start_s || !inside(start_s, end_s) {
                    continue;
                }
                let length_s = end_s - start_s;
                let counted_from_s = start_s + SETTLE_S.min(length_s / 4.0);
                let counted_to_s = end_s - RELEASE_S.min(length_s / 4.0);
                let steps = (((counted_to_s - counted_from_s) / STEP_S).round() as usize).max(1);
                notes.push(SheetNote {
                    start_s,
                    end_s,
                    pitch: note.pitch,
                    kind: note.kind,
                    line: lines.len(),
                    weight: f64::from(note.length) * weight(note.kind),
                    counted_from_s,
                    counted_to_s,
                    steps,
                    first_step: total_steps,
                });
                total_steps += steps;
            }
            if notes.len() == first {
                continue;
            }
            let range = first..notes.len();
            let counts = notes[range.clone()].iter().any(|n| n.weight > 0.0);
            lines.push(SheetLine {
                notes: range,
                text: text.trim().replace('~', ""),
                counts,
            });
        }
        let total_weight = notes.iter().map(|n| n.weight).sum();
        let counted_lines = lines.iter().filter(|l| l.counts).count();
        Sheet {
            notes,
            lines,
            total_weight,
            counted_lines,
            total_steps,
        }
    }

    /// The note sounding at `song_s`, if any.
    pub fn note_at(&self, song_s: f64) -> Option<usize> {
        let after = self.notes.partition_point(|n| n.start_s <= song_s);
        let index = after.checked_sub(1)?;
        (song_s < self.notes[index].end_s).then_some(index)
    }
}

/// What one singer has hit so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub difficulty: Difficulty,
    /// One entry per counted step of every note: hit or not.
    steps: Vec<bool>,
    /// Hit steps per note, kept up to date with `steps`.
    hit: Vec<usize>,
}

impl Score {
    pub fn new(sheet: &Sheet, difficulty: Difficulty) -> Score {
        Score {
            difficulty,
            steps: vec![false; sheet.total_steps],
            hit: vec![0; sheet.notes.len()],
        }
    }

    /// One mic step at `song_s`: `midi` is the sung pitch as a MIDI number,
    /// `None` for no clear pitch; `loud` whether the sound was above the
    /// mic's sensitivity.
    pub fn add(&mut self, sheet: &Sheet, song_s: f64, midi: Option<f32>, loud: bool) {
        let Some(index) = sheet.note_at(song_s) else {
            return;
        };
        let note = &sheet.notes[index];
        if song_s < note.counted_from_s || song_s >= note.counted_to_s {
            return;
        }
        let step = (((song_s - note.counted_from_s) / STEP_S) as usize).min(note.steps - 1);
        let target = 60.0 + f64::from(note.pitch);
        let hit = hits(
            note.kind,
            midi.map(f64::from),
            loud,
            target,
            self.difficulty,
        );
        let slot = &mut self.steps[note.first_step + step];
        if *slot != hit {
            *slot = hit;
            if hit {
                self.hit[index] += 1;
            } else {
                self.hit[index] -= 1;
            }
        }
    }

    /// The share of a note's steps hit, 0 to 1.
    pub fn fraction(&self, sheet: &Sheet, note: usize) -> f64 {
        let steps = sheet.notes[note].steps;
        self.hit[note] as f64 / steps as f64
    }

    /// The share of a line hit, weighted by its notes' weights.
    pub fn line_fraction(&self, sheet: &Sheet, line: usize) -> f64 {
        let notes = sheet.lines[line].notes.clone();
        let weight: f64 = sheet.notes[notes.clone()].iter().map(|n| n.weight).sum();
        if weight <= 0.0 {
            return 0.0;
        }
        notes
            .map(|i| sheet.notes[i].weight * self.fraction(sheet, i))
            .sum::<f64>()
            / weight
    }

    /// Everything about this performance. Can be asked at any time: during
    /// the song it gives the points so far.
    pub fn outcome(&self, sheet: &Sheet) -> Outcome {
        let mut out = Outcome::default();
        for (i, note) in sheet.notes.iter().enumerate() {
            if note.weight <= 0.0 {
                continue;
            }
            let fraction = self.fraction(sheet, i);
            let points = NOTE_POINTS * note.weight / sheet.total_weight * fraction;
            let hit = fraction >= NOTE_HIT;
            if note.kind.is_golden() {
                out.golden_points += points;
                out.golden_total += 1;
                out.golden_hit += u32::from(hit);
            } else {
                out.note_points += points;
                out.notes_total += 1;
                out.notes_hit += u32::from(hit);
            }
        }
        for (i, line) in sheet.lines.iter().enumerate() {
            if !line.counts {
                continue;
            }
            let fraction = self.line_fraction(sheet, i);
            out.line_points += LINE_POINTS / sheet.counted_lines as f64 * line_bonus(fraction);
            out.lines_total += 1;
            out.lines_perfect += u32::from(fraction >= PERFECT_LINE);
        }
        // Full precision until here; rounded once.
        out.total = (out.note_points + out.golden_points + out.line_points).round() as u32;
        out
    }
}

/// A performance's points and counts, for the results screen and the
/// database (SPEC section 10).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Outcome {
    pub total: u32,
    /// Points from normal and rap notes, golden notes, and lines.
    pub note_points: f64,
    pub golden_points: f64,
    pub line_points: f64,
    pub notes_hit: u32,
    pub notes_total: u32,
    pub golden_hit: u32,
    pub golden_total: u32,
    pub lines_perfect: u32,
    pub lines_total: u32,
}

/// Who wins, SPEC section 7: the highest score, whatever the difficulty;
/// equal scores share the win. With `teams`, the team with more points
/// together wins, and all its members do. Nobody wins with 0 points. Alone,
/// nobody gets the crown here: that needs a personal best (milestone 9).
pub fn winners(scores: &[u32], teams: Option<&[usize]>) -> Vec<bool> {
    if scores.len() < 2 {
        return vec![false; scores.len()];
    }
    if let Some(team) = teams {
        let total = |side: usize| -> u64 {
            scores
                .iter()
                .zip(team)
                .filter(|(_, t)| **t == side)
                .map(|(s, _)| u64::from(*s))
                .sum()
        };
        let best = total(0).max(total(1));
        return team
            .iter()
            .map(|&side| best > 0 && total(side) == best)
            .collect();
    }
    let best = scores.iter().copied().max().unwrap_or(0);
    scores.iter().map(|&s| best > 0 && s == best).collect()
}

/// By how much the winners won: over the best of the rest, or between the
/// teams. 0 when everyone won.
pub fn margin(scores: &[u32], teams: Option<&[usize]>) -> u32 {
    if let Some(team) = teams {
        let total = |side: usize| -> u32 {
            scores
                .iter()
                .zip(team)
                .filter(|(_, t)| **t == side)
                .map(|(s, _)| *s)
                .sum()
        };
        return total(0).abs_diff(total(1));
    }
    let won = winners(scores, None);
    let best = scores.iter().copied().max().unwrap_or(0);
    let rest = scores
        .iter()
        .zip(&won)
        .filter(|(_, w)| !**w)
        .map(|(s, _)| *s)
        .max();
    rest.map_or(0, |rest| best - rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song;

    /// Two lines: a normal, a golden and a rap note, then a normal and a
    /// freestyle one. #BPM 300: a beat is 0.05 s.
    const SONG: &str = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:1000\n\
        : 0 10 0 la\n* 12 10 4 la\nR 24 6 0 ta\n- 32\n\
        : 40 20 7 la\nF 62 8 0 hm\nE\n";

    fn sheet_of(text: &str, voice: usize) -> Sheet {
        let song = song::parse(text.as_bytes()).expect("parses").song;
        Sheet::new(&song, &song.voices[voice])
    }

    /// Sings every 10 ms from 0 to 10 s; `pitch` gives the MIDI note for a
    /// note's file pitch, or `None` for silence.
    fn sing(sheet: &Sheet, difficulty: Difficulty, pitch: impl Fn(i32) -> Option<f32>) -> Outcome {
        let mut score = Score::new(sheet, difficulty);
        for i in 0..1000 {
            let t = f64::from(i) * STEP_S + 0.003;
            let midi = sheet.note_at(t).and_then(|n| pitch(sheet.notes[n].pitch));
            score.add(sheet, t, midi, midi.is_some());
        }
        score.outcome(sheet)
    }

    fn exact(pitch: i32) -> Option<f32> {
        Some(60.0 + pitch as f32)
    }

    #[test]
    fn a_perfect_singer_gets_10000() {
        let sheet = sheet_of(SONG, 0);
        let out = sing(&sheet, Difficulty::Hard, exact);
        assert_eq!(out.total, 10_000, "{out:?}");
        assert_eq!((out.notes_hit, out.notes_total), (3, 3));
        assert_eq!((out.golden_hit, out.golden_total), (1, 1));
        assert_eq!((out.lines_perfect, out.lines_total), (2, 2));
        // The golden note weighs twice: 10 beats * 2 of 56 weighted beats.
        assert!((out.golden_points - 9000.0 * 20.0 / 56.0).abs() < 1e-6);
    }

    #[test]
    fn a_silent_singer_gets_nothing() {
        let sheet = sheet_of(SONG, 0);
        let out = sing(&sheet, Difficulty::Easy, |_| None);
        assert_eq!(out.total, 0);
        assert_eq!(out.notes_hit + out.golden_hit + out.lines_perfect, 0);
    }

    #[test]
    fn an_octave_off_is_still_perfect() {
        let sheet = sheet_of(SONG, 0);
        let low = sing(&sheet, Difficulty::Hard, |p| Some(48.0 + p as f32));
        let high = sing(&sheet, Difficulty::Hard, |p| Some(84.0 + p as f32));
        assert_eq!(low.total, 10_000);
        assert_eq!(high.total, 10_000);
    }

    #[test]
    fn one_semitone_off_at_each_difficulty() {
        let sheet = sheet_of(SONG, 0);
        let flat = |p: i32| Some(59.0 + p as f32);
        assert_eq!(sing(&sheet, Difficulty::Easy, flat).total, 10_000);
        assert_eq!(sing(&sheet, Difficulty::Medium, flat).total, 10_000);
        // On Hard only the rap note hits: any voice does. It is 6 of its
        // line's 36 weighted beats, which earns some of the line's bonus.
        let hard = sing(&sheet, Difficulty::Hard, flat);
        let expected = 9000.0 * 6.0 / 56.0 + 500.0 * (6.0 / 36.0) / 0.9_f64;
        assert_eq!(hard.total, expected.round() as u32);
        // Two semitones: Easy still, Medium not (only the rap note again).
        let two = |p: i32| Some(58.0 + p as f32);
        assert_eq!(sing(&sheet, Difficulty::Easy, two).total, 10_000);
        assert_eq!(sing(&sheet, Difficulty::Medium, two).total, hard.total);
    }

    #[test]
    fn tolerances_are_ultrastar_deluxes_on_rounded_pitches() {
        // UltraStar Deluxe rounds to a semitone, then allows 2, 1 or 0:
        // just under half a semitone more still rounds onto the allowed one.
        let target = 60.0;
        for (difficulty, allowed) in [
            (Difficulty::Easy, 2.0),
            (Difficulty::Medium, 1.0),
            (Difficulty::Hard, 0.0),
        ] {
            let hit = |sung: f64| hits(NoteKind::Normal, Some(sung), true, target, difficulty);
            assert!(hit(target + allowed + 0.45), "{difficulty:?}");
            assert!(hit(target - allowed - 0.45), "{difficulty:?}");
            assert!(!hit(target + allowed + 0.55), "{difficulty:?}");
        }
    }

    #[test]
    fn rap_needs_only_a_voice_and_freestyle_never_counts() {
        let sheet = sheet_of(SONG, 0);
        // More than 1.5 semitones from every pitched note (0, 4 and 7).
        let out = sing(&sheet, Difficulty::Medium, |_| Some(69.5));
        assert_eq!((out.notes_hit, out.golden_hit), (1, 0));
        // Freestyle is not in the counts.
        assert_eq!(out.notes_total, 3);
        let freestyle = sheet.notes.iter().find(|n| n.kind == NoteKind::Freestyle);
        assert_eq!(freestyle.map(|n| n.weight), Some(0.0));
    }

    #[test]
    fn rap_is_hit_by_sound_without_a_clear_pitch() {
        // Speech: loud enough, but no pitch.
        assert!(hits(NoteKind::Rap, None, true, 60.0, Difficulty::Hard));
        assert!(hits(
            NoteKind::GoldenRap,
            None,
            true,
            60.0,
            Difficulty::Hard
        ));
        assert!(!hits(NoteKind::Rap, None, false, 60.0, Difficulty::Easy));
        // A sung note needs its pitch.
        assert!(!hits(NoteKind::Normal, None, true, 60.0, Difficulty::Easy));
    }

    #[test]
    fn a_line_of_only_freestyle_does_not_count() {
        let text = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n\
            : 0 10 0 la\n- 12\nF 20 10 0 hm\nE\n";
        let sheet = sheet_of(text, 0);
        let out = sing(&sheet, Difficulty::Medium, exact);
        assert_eq!(out.lines_total, 1);
        assert_eq!(out.total, 10_000);
    }

    #[test]
    fn uneven_duet_parts_are_each_out_of_10000() {
        let text = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n\
            P1\n: 0 10 0 la\n: 12 10 2 la\n- 24\n: 30 40 4 la\n\
            P2\n: 80 4 5 oh\nE\n";
        for voice in [0, 1] {
            let sheet = sheet_of(text, voice);
            assert_eq!(sing(&sheet, Difficulty::Medium, exact).total, 10_000);
        }
    }

    #[test]
    fn line_points_are_in_proportion_and_full_from_90_percent() {
        let sheet = sheet_of(SONG, 0);
        // The first line's first note and its rap note (both at pitch 0):
        // 16 of its 36 weighted beats. Nothing of the second line.
        let out = sing(&sheet, Difficulty::Medium, |p| (p == 0).then_some(60.0));
        let expected = 500.0 * (16.0 / 36.0) / 0.9;
        assert!((out.line_points - expected).abs() < 1e-9, "{out:?}");
        assert_eq!(line_bonus(0.0), 0.0);
        assert_eq!(line_bonus(0.45), 0.5);
        assert_eq!(line_bonus(0.9), 1.0);
        assert_eq!(line_bonus(1.0), 1.0);
    }

    #[test]
    fn the_start_of_a_note_is_not_counted() {
        let sheet = sheet_of(SONG, 0);
        let mut score = Score::new(&sheet, Difficulty::Medium);
        // First note: 1.0 to 1.5 s. Its first 60 ms don't count.
        for i in 0..6 {
            score.add(&sheet, 1.003 + f64::from(i) * STEP_S, Some(60.0), true);
        }
        assert_eq!(score.fraction(&sheet, 0), 0.0);
        score.add(&sheet, 1.065, Some(60.0), true);
        assert!(score.fraction(&sheet, 0) > 0.0);
        // A short note settles for a quarter of its length only.
        let short = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n: 0 2 0 a\nE\n";
        let sheet = sheet_of(short, 0);
        let mut score = Score::new(&sheet, Difficulty::Medium);
        score.add(&sheet, 0.03, Some(60.0), true);
        assert!(score.fraction(&sheet, 0) > 0.0);
    }

    #[test]
    fn the_end_of_a_note_is_not_counted() {
        let sheet = sheet_of(SONG, 0);
        let mut score = Score::new(&sheet, Difficulty::Medium);
        // First note: 1.0 to 1.5 s. Moving on in its last 40 ms costs nothing.
        for i in 0..4 {
            score.add(&sheet, 1.463 + f64::from(i) * STEP_S, Some(66.0), true);
        }
        assert_eq!(score.fraction(&sheet, 0), 0.0);
        for i in 0..40 {
            score.add(&sheet, 1.063 + f64::from(i) * STEP_S, Some(60.0), true);
        }
        assert_eq!(score.fraction(&sheet, 0), 1.0);
    }

    #[test]
    fn singing_a_part_again_replaces_it() {
        let sheet = sheet_of(SONG, 0);
        let mut score = Score::new(&sheet, Difficulty::Medium);
        for i in 0..50 {
            score.add(&sheet, 1.003 + f64::from(i) * STEP_S, Some(60.0), true);
        }
        let once = score.fraction(&sheet, 0);
        // A rewind, then the same part again, wrongly.
        for i in 0..50 {
            score.add(&sheet, 1.003 + f64::from(i) * STEP_S, Some(66.0), true);
        }
        assert!(once > 0.8);
        assert_eq!(score.fraction(&sheet, 0), 0.0);
    }

    #[test]
    fn start_and_end_limit_what_counts() {
        let text = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n#START:1\n#END:3000\n\
            : 0 10 0 cut\n- 12\n: 30 10 0 in\n- 50\n: 70 10 0 cut\nE\n";
        let sheet = sheet_of(text, 0);
        assert_eq!(sheet.notes.len(), 1);
        assert_eq!(sheet.lines.len(), 1);
        assert_eq!(sheet.lines[0].text, "in");
    }

    /// SPEC section 13: the generated test song's tones, through the real
    /// pitch detector, are a perfect singer at every difficulty.
    #[test]
    fn the_test_song_through_the_pitch_detector_scores_near_10000() {
        use crate::audio::pitch::{DEFAULT_MIN_LEVEL, PitchAnalyzer, RATE};
        for duet in [false, true] {
            let generated = crate::testsong::generate(duet);
            let song = song::parse(generated.text.as_bytes()).expect("parses").song;
            let mut steps = Vec::new();
            PitchAnalyzer::new(DEFAULT_MIN_LEVEL).push(&generated.samples, &mut steps);
            for voice in 0..song.voices.len() {
                let sheet = Sheet::new(&song, &song.voices[voice]);
                for difficulty in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
                    let mut score = Score::new(&sheet, difficulty);
                    for step in &steps {
                        let at_s = step.sample as f64 / f64::from(RATE);
                        score.add(&sheet, at_s, step.midi, step.loud);
                    }
                    let out = score.outcome(&sheet);
                    assert!(out.total >= 9900, "{difficulty:?}: {out:?}");
                }
            }
        }
    }

    #[test]
    fn octaves_are_ignored_in_the_distance() {
        assert_eq!(distance(60.0, 60.0), 0.0);
        assert_eq!(distance(72.5, 60.0), 0.5);
        assert_eq!(distance(59.0, 60.0), 1.0);
        assert_eq!(distance(66.0, 60.0), 6.0);
        assert_eq!(distance(43.0, 60.0), 5.0);
    }

    #[test]
    fn stars_fill_to_five_at_9000() {
        assert_eq!(stars(0), 0.0);
        assert_eq!(stars(4500), 2.5);
        assert_eq!(stars(9000), 5.0);
        assert_eq!(stars(10_000), 5.0);
    }

    #[test]
    fn the_highest_score_wins_and_ties_share() {
        assert_eq!(winners(&[8460, 8340], None), [true, false]);
        assert_eq!(winners(&[5000, 5000, 100], None), [true, true, false]);
        assert_eq!(margin(&[8460, 8340], None), 120);
        assert_eq!(margin(&[5000, 5000], None), 0);
        // Alone: no crown until personal bests exist.
        assert_eq!(winners(&[9000], None), [false]);
        // Nobody sang: nobody wins.
        assert_eq!(winners(&[0, 0], None), [false, false]);
        assert_eq!(winners(&[0, 0, 0, 0], Some(&[0, 0, 1, 1])), [false; 4]);
    }

    #[test]
    fn duet_teams_win_together() {
        let teams = [0, 0, 1, 1];
        assert_eq!(
            winners(&[3000, 4000, 6000, 500], Some(&teams)),
            [true, true, false, false]
        );
        assert_eq!(margin(&[3000, 4000, 6000, 500], Some(&teams)), 500);
    }
}
