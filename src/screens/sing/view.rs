//! Where things go in the note area. SPEC section 8, "Singing".
//!
//! - Notes scroll right to left at a constant speed.
//! - Height is pitch: one semitone is always the same distance, and the
//!   range is fixed for the whole song. If the song's range doesn't fit,
//!   the view glides slowly between lines.
//! - In breaks over 6 s the note area fades out, and it is back 3 s before
//!   the next note.
//!
//! Pure: times in seconds, pitches in semitones, no drawing.

use crate::song::timing::{beat_to_seconds, seconds_per_beat};
use crate::song::{NoteKind, Song, Voice};

/// Scroll speed, a setting. SPEC section 8: pixels per second at 1280 wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
}

impl ScrollSpeed {
    pub fn pixels_per_second(self) -> f32 {
        match self {
            ScrollSpeed::Slow => 150.0,
            ScrollSpeed::Normal => 200.0,
            ScrollSpeed::Fast => 270.0,
        }
    }
}

/// A note with its times in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedNote {
    pub start_s: f64,
    pub end_s: f64,
    /// The same span in beats: from `start_beat` up to, not including,
    /// `end_beat`.
    pub start_beat: i32,
    pub end_beat: i32,
    pub pitch: i32,
    pub kind: NoteKind,
}

/// One voice, ready to draw.
#[derive(Debug, Clone)]
pub struct TimedVoice {
    pub notes: Vec<TimedNote>,
    /// Each note's syllable, trimmed, in the same order as `notes`.
    pub syllables: Vec<String>,
    /// Where beat 0 is, and how long a beat lasts, in seconds.
    pub gap_s: f64,
    pub beat_s: f64,
    /// Where each line ends: a thin vertical mark.
    pub line_ends_s: Vec<f64>,
    /// Each line's time span and pitch range, for the pitch view.
    lines: Vec<LineRange>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct LineRange {
    start_s: f64,
    end_s: f64,
    low: i32,
    high: i32,
}

impl TimedVoice {
    /// Semitones from the lowest to the highest note.
    pub fn pitch_range(&self) -> i32 {
        let low = self.lines.iter().map(|l| l.low).min().unwrap_or(0);
        let high = self.lines.iter().map(|l| l.high).max().unwrap_or(0);
        high - low
    }

    pub fn new(song: &Song, voice: &Voice) -> Self {
        let seconds = |beat: i32| beat_to_seconds(song, f64::from(beat));
        let mut notes: Vec<(TimedNote, String)> = Vec::new();
        let mut line_ends_s = Vec::new();
        let mut lines = Vec::new();
        for line in &voice.lines {
            let (Some(first), Some(last)) = (line.notes.first(), line.notes.last()) else {
                continue;
            };
            for note in &line.notes {
                let timed = TimedNote {
                    start_s: seconds(note.start_beat),
                    end_s: seconds(note.end_beat()),
                    start_beat: note.start_beat,
                    end_beat: note.end_beat(),
                    pitch: note.pitch,
                    kind: note.kind,
                };
                notes.push((timed, crate::song::lyrics::shown(note.text.trim())));
            }
            line_ends_s.push(seconds(last.end_beat()));
            lines.push(LineRange {
                start_s: seconds(first.start_beat),
                end_s: seconds(last.end_beat()),
                low: line.notes.iter().map(|n| n.pitch).min().unwrap_or(0),
                high: line.notes.iter().map(|n| n.pitch).max().unwrap_or(0),
            });
        }
        notes.sort_by(|a, b| a.0.start_s.total_cmp(&b.0.start_s));
        let (notes, syllables) = notes.into_iter().unzip();
        TimedVoice {
            notes,
            syllables,
            gap_s: song.gap_s,
            beat_s: seconds_per_beat(song.bpm),
            line_ends_s,
            lines,
        }
    }
}

/// How long a glide between two pitch ranges takes.
const GLIDE_S: f64 = 1.5;

/// Which pitch sits at the bottom of a lane, over the song.
#[derive(Debug, Clone, PartialEq)]
pub struct PitchView {
    /// Semitones from the bottom of the lane to the top.
    pub span: f64,
    first_low: f64,
    glides: Vec<Glide>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Glide {
    from_s: f64,
    to_s: f64,
    low: f64,
}

impl PitchView {
    /// `span` is how many semitones fit between the lowest and the highest
    /// note position in the lane.
    pub fn new(voice: &TimedVoice, span: f64) -> Self {
        let lines = &voice.lines;
        let song_low = lines.iter().map(|l| l.low).min().unwrap_or(0);
        let song_high = lines.iter().map(|l| l.high).max().unwrap_or(0);
        let (song_low, song_high) = (f64::from(song_low), f64::from(song_high));

        // The whole song fits: centre it, and never move.
        // (The screen sizes semitones so a range fits exactly: allow for
        // rounding.)
        if song_high - song_low <= span + 1e-6 || lines.is_empty() {
            return PitchView {
                span,
                first_low: (song_low + song_high) / 2.0 - span / 2.0,
                glides: Vec::new(),
            };
        }

        // Each line gets a view that shows all of it, moving as little as
        // possible from the previous line's view, and never past the song's
        // own range.
        let clamp = |low: f64| low.clamp(song_low, song_high - span);
        let fit = |previous: f64, line: &LineRange| {
            let (low, high) = (f64::from(line.low), f64::from(line.high));
            let low = if high - low > span {
                (low + high) / 2.0 - span / 2.0
            } else if low < previous {
                low
            } else if high > previous + span {
                high - span
            } else {
                previous
            };
            clamp(low)
        };
        let first_low = fit(clamp(f64::from(lines[0].low)), &lines[0]);
        let mut glides = Vec::new();
        let mut previous = first_low;
        for pair in lines.windows(2) {
            let (before, line) = (&pair[0], &pair[1]);
            let low = fit(previous, line);
            if low != previous {
                // Start once the previous line is over, and be done by the
                // time the new line starts if the break allows it.
                let to_s = (before.end_s + GLIDE_S).min(line.start_s).max(before.end_s);
                glides.push(Glide {
                    from_s: to_s - GLIDE_S,
                    to_s,
                    low,
                });
                previous = low;
            }
        }
        PitchView {
            span,
            first_low,
            glides,
        }
    }

    /// The pitch at the bottom of the lane at `time_s`.
    pub fn low_at(&self, time_s: f64) -> f64 {
        let mut low = self.first_low;
        for glide in &self.glides {
            if time_s <= glide.from_s {
                break;
            }
            let progress = ((time_s - glide.from_s) / (glide.to_s - glide.from_s)).min(1.0);
            low += (glide.low - low) * smoothstep(progress);
        }
        low
    }

    /// Where a pitch sits from 0 (bottom of the lane) to 1 (top). Notes
    /// outside the view are held at the edge.
    pub fn height_of(&self, pitch: f64, time_s: f64) -> f64 {
        if self.span <= 0.0 {
            return 0.5;
        }
        ((pitch - self.low_at(time_s)) / self.span).clamp(0.0, 1.0)
    }
}

fn smoothstep(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Breaks longer than this hide the note area.
const LONG_BREAK_S: f64 = 6.0;
/// The note area starts fading this long after the last note...
const HIDE_AFTER_S: f64 = 1.0;
/// ...and is fully back this long before the next.
const BACK_BEFORE_S: f64 = 3.0;
const FADE_S: f64 = 0.5;

/// How visible the note area is at `time_s`, from 0 to 1. `song_start_s` is
/// where playback starts (`#START` or 0): a long intro counts as a break.
pub fn note_area_visibility(voice: &TimedVoice, song_start_s: f64, time_s: f64) -> f32 {
    let notes = &voice.notes;
    if notes.is_empty() {
        return 0.0;
    }
    // A note is playing: fully visible.
    let mut previous_end = None;
    let mut next_start = None;
    for note in notes {
        if note.start_s <= time_s {
            if time_s < note.end_s {
                return 1.0;
            }
            previous_end = Some(previous_end.map_or(note.end_s, |e: f64| e.max(note.end_s)));
        } else {
            next_start = Some(note.start_s);
            break;
        }
    }
    let next_start = next_start.unwrap_or(f64::INFINITY);
    let break_length = next_start - previous_end.unwrap_or(song_start_s);
    if break_length <= LONG_BREAK_S {
        return 1.0;
    }
    // Before the first note, act as if a note ended well before the start,
    // so a long intro is hidden from the first frame.
    let previous_end = previous_end.unwrap_or(song_start_s - HIDE_AFTER_S - FADE_S);
    let fading_out = 1.0 - ((time_s - previous_end - HIDE_AFTER_S) / FADE_S).clamp(0.0, 1.0);
    let fading_in = ((time_s - (next_start - BACK_BEFORE_S - FADE_S)) / FADE_S).clamp(0.0, 1.0);
    fading_out.max(fading_in) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::parse;

    fn voice(body: &str) -> TimedVoice {
        // 0.05 s per beat, beat 0 at 0 s.
        let text = format!("#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n{body}E\n");
        let song = parse(text.as_bytes()).expect("test song parses").song;
        TimedVoice::new(&song, &song.voices[0])
    }

    #[test]
    fn speeds_match_the_spec() {
        assert_eq!(ScrollSpeed::default().pixels_per_second(), 200.0);
        assert_eq!(ScrollSpeed::Slow.pixels_per_second(), 150.0);
        assert_eq!(ScrollSpeed::Fast.pixels_per_second(), 270.0);
    }

    #[test]
    fn notes_and_line_ends_in_seconds() {
        let v = voice(": 0 10 0 a\n- 20\n* 40 10 5 b\nF 60 4 5 c\n");
        assert_eq!(v.notes.len(), 3);
        assert!((v.notes[1].start_s - 2.0).abs() < 1e-9);
        assert_eq!(v.notes[1].kind, NoteKind::Golden);
        assert_eq!(v.line_ends_s.len(), 2);
        assert!((v.line_ends_s[0] - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_song_that_fits_is_centred_and_never_moves() {
        let v = voice(": 0 10 0 a\n- 20\n: 40 10 10 b\n- 60\n: 80 10 4 c\n");
        let view = PitchView::new(&v, 20.0);
        for t in [0.0, 2.0, 3.0, 100.0] {
            assert_eq!(view.low_at(t), -5.0);
        }
        assert_eq!(view.height_of(0.0, 0.0), 0.25);
        assert_eq!(view.height_of(10.0, 0.0), 0.75);
    }

    #[test]
    fn a_wide_song_glides_between_lines() {
        // Line 1 sits at 0..4, line 2 at 20..24, span 10: too wide.
        let v = voice(": 0 10 0 a\n: 10 10 4 b\n- 30\n: 100 10 20 c\n: 110 10 24 d\n");
        let view = PitchView::new(&v, 10.0);
        // First line in view from the start.
        let low = view.low_at(0.0);
        assert!(low <= 0.0 && low + 10.0 >= 4.0, "low {low}");
        // Line 1 ends at 1 s, line 2 starts at 5 s: glide from 1 to 2.5 s.
        assert_eq!(view.low_at(1.0), low);
        let middle = view.low_at(1.75);
        assert!(middle > low && middle < 14.0, "middle {middle}");
        assert_eq!(view.low_at(2.5), 14.0);
        assert_eq!(view.low_at(60.0), 14.0);
        // Smooth: no step larger than a small fraction per 10 ms.
        let mut previous = view.low_at(0.0);
        for i in 0..600 {
            let now = view.low_at(f64::from(i) * 0.01);
            assert!((now - previous).abs() < 0.2, "jump at {i}");
            previous = now;
        }
    }

    #[test]
    fn a_short_break_makes_the_glide_finish_on_time() {
        // Line 2 starts 0.5 s after line 1 ends.
        let v = voice(": 0 10 0 a\n- 12\n: 20 10 30 b\n");
        let view = PitchView::new(&v, 10.0);
        assert_eq!(view.low_at(1.0), 20.0, "done when the line starts");
    }

    #[test]
    fn notes_outside_the_view_stay_at_the_edge() {
        let v = voice(": 0 10 0 a\n: 10 10 2 b\n");
        let view = PitchView::new(&v, 10.0);
        assert_eq!(view.height_of(40.0, 0.0), 1.0);
        assert_eq!(view.height_of(-40.0, 0.0), 0.0);
    }

    #[test]
    fn long_breaks_fade_out_and_return_early() {
        // Notes at 0-0.5 s and 10-10.5 s: a 9.5 s break.
        let v = voice(": 0 10 0 a\n- 20\n: 200 10 0 b\n");
        let at = |t| note_area_visibility(&v, 0.0, t);
        assert_eq!(at(0.2), 1.0);
        assert_eq!(at(1.4), 1.0, "still there just after the note");
        assert!(at(1.75) > 0.0 && at(1.75) < 1.0, "fading");
        assert_eq!(at(3.0), 0.0, "hidden in the break");
        assert_eq!(at(6.4), 0.0);
        assert!(at(6.75) > 0.0 && at(6.75) < 1.0, "coming back");
        assert_eq!(at(7.0), 1.0, "back 3 s before the next note");
    }

    #[test]
    fn short_breaks_keep_the_notes() {
        let v = voice(": 0 10 0 a\n- 20\n: 120 10 0 b\n");
        for t in [0.6, 2.0, 4.0, 5.9] {
            assert_eq!(note_area_visibility(&v, 0.0, t), 1.0, "at {t}");
        }
    }

    #[test]
    fn a_long_intro_is_hidden_from_the_start() {
        let v = voice(": 400 10 0 a\n");
        let at = |t| note_area_visibility(&v, 0.0, t);
        assert_eq!(at(0.0), 0.0);
        assert_eq!(at(16.4), 0.0);
        assert_eq!(at(17.0), 1.0);
        // With #START close to the first note, the intro is short.
        assert_eq!(note_area_visibility(&v, 15.0, 15.0), 1.0);
    }

    #[test]
    fn the_end_of_the_song_fades_out() {
        let v = voice(": 0 10 0 a\n");
        assert_eq!(note_area_visibility(&v, 0.0, 0.6), 1.0);
        assert_eq!(note_area_visibility(&v, 0.0, 30.0), 0.0);
    }
}
