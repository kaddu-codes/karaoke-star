//! From microphone samples to sung pitch. SPEC section 6.
//!
//! A window of 2048 samples moves on by 480 (10 ms at 48 kHz). Each step
//! gives a result: a pitch, or "no voice" when the sound is too quiet or
//! too unclear.
//!
//! The pitch is McLeod's method, built from the `pitch-detection` crate's
//! parts rather than its `McLeodDetector`. That one takes the first peak
//! above a fixed clarity, and its peaks shrink with the period (a pure
//! 80 Hz tone reaches only 0.71), so deep voices were lost and strong
//! overtones of higher voices won. Here each peak is scaled back up for
//! the shrinking, and the first peak close to the best one is taken. A median over the last five results removes single-step
//! jumps, at the cost of two steps (20 ms) of delay, which the timestamps
//! account for. Before the median, a result about a whole octave from the
//! last one is moved back to that octave: the detector sometimes locks onto
//! a harmonic for a few steps, and pitch is compared without octaves anyway.
//!
//! Pure: samples in, results out. No SDL, no threads.

use pitch_detection::detector::internals::{DetectorInternals, normalized_square_difference};
use pitch_detection::utils::peak::{PeakCorrection, correct_peak, detect_peaks};

pub const RATE: u32 = 48_000;
pub const WINDOW: usize = 2048;
pub const STEP: usize = 480;
pub const LOWEST_HZ: f32 = 70.0;
pub const HIGHEST_HZ: f32 = 1100.0;
/// How clear the best peak must be, 0 to 1 (a pure tone is 1 at any
/// pitch). Below, the step has no pitch. At 0.8 a deep voice with some
/// breath in it lost a third of its steps; plain noise stays far below.
const CLARITY: f32 = 0.7;
/// The first peak at least this share of the best one is the period. The
/// McLeod paper suggests 0.8 to 1; lower picks overtones more often.
const PEAK_PICK: f32 = 0.9;
/// A result this close (in semitones) to a whole number of octaves away
/// from the last one is taken as an octave error.
const OCTAVE_ERROR_WITHIN: f32 = 1.0;
/// Results in the median filter: SPEC says 3 to 5.
const MEDIAN: usize = 5;
/// Default sensitivity: quieter than this (RMS of the window) is no voice.
/// About -40 dB below full scale. Becomes a setting in milestone 10b.
pub const DEFAULT_MIN_LEVEL: f32 = 0.01;

/// One step's answer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitchStep {
    /// The sample at the middle of the window this result describes,
    /// counted from the first sample the mic delivered.
    pub sample: u64,
    /// MIDI note number (60 = C4), with fractions. `None`: no voice, or
    /// no clear pitch.
    pub midi: Option<f32>,
    /// Louder than the sensitivity, pitch or not: enough for a rap note.
    pub loud: bool,
    /// Loudness of the window, RMS from 0 to 1.
    pub level: f32,
    /// The window's loudest sample, 0 to 1: near 1 it clips.
    pub peak: f32,
}

/// `midi = 69 + 12 * log2(freq / 440)`.
pub fn midi_from_hz(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// A note's name for people: `A4`, `C#3`.
pub fn note_name(midi: f32) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let number = midi.round() as i32;
    let octave = number.div_euclid(12) - 1;
    format!("{}{octave}", NAMES[number.rem_euclid(12) as usize])
}

/// The sung pitch moved by whole octaves to be nearest the target, so deep
/// voices stay on screen and sing the same notes (SPEC section 8). Both in
/// semitones on the same scale.
pub fn nearest_octave(sung: f64, target: f64) -> f64 {
    sung + 12.0 * ((target - sung) / 12.0).round()
}

pub struct PitchAnalyzer {
    /// The crate's FFT buffers, reused for every step.
    internals: DetectorInternals<f32>,
    /// Peaks of the current step, reused.
    peaks: Vec<(usize, f32, f32)>,
    min_level: f32,
    /// The last `WINDOW` samples as a circle: `next` is where the newest
    /// goes, which is also where the oldest is once it is full.
    ring: Vec<f32>,
    next: usize,
    filled: usize,
    /// The window in order, oldest first, copied out of `ring` for each step.
    window: Vec<f32>,
    /// Samples seen so far.
    total: u64,
    /// New samples since the last step.
    since_step: usize,
    /// Raw results waiting for the median, oldest first.
    recent: Vec<PitchStep>,
    /// The last filtered pitch, while the voice goes on.
    last: Option<f32>,
}

impl PitchAnalyzer {
    pub fn new(min_level: f32) -> PitchAnalyzer {
        PitchAnalyzer {
            internals: DetectorInternals::new(WINDOW, WINDOW / 2),
            peaks: Vec::new(),
            min_level,
            ring: vec![0.0; WINDOW],
            next: 0,
            filled: 0,
            window: vec![0.0; WINDOW],
            total: 0,
            since_step: 0,
            recent: Vec::with_capacity(MEDIAN),
            last: None,
        }
    }

    pub fn set_min_level(&mut self, min_level: f32) {
        self.min_level = min_level;
    }

    /// Feeds samples in the order they were recorded. Appends a filtered
    /// result to `out` for every step completed.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<PitchStep>) {
        for &sample in samples {
            self.ring[self.next] = sample;
            self.next = (self.next + 1) % WINDOW;
            self.filled = (self.filled + 1).min(WINDOW);
            self.total += 1;
            self.since_step += 1;
            if self.filled == WINDOW && self.since_step >= STEP {
                self.since_step = 0;
                let raw = self.analyse();
                if let Some(filtered) = self.filter(raw) {
                    out.push(filtered);
                }
            }
        }
    }

    /// Forgets everything, for example after a gap in the recording.
    pub fn reset(&mut self) {
        self.filled = 0;
        self.since_step = 0;
        self.recent.clear();
        self.last = None;
    }

    /// Restarts the sample count, so that `sample` in results is counted
    /// from here.
    pub fn set_total(&mut self, total: u64) {
        self.total = total;
    }

    fn analyse(&mut self) -> PitchStep {
        let sample = self.total - (WINDOW / 2) as u64;
        // Oldest first: from `next` to the end, then the start.
        let (newer, older) = self.ring.split_at(self.next);
        self.window[..older.len()].copy_from_slice(older);
        self.window[older.len()..].copy_from_slice(newer);
        let squares: f32 = self.window.iter().map(|s| s * s).sum();
        let level = (squares / WINDOW as f32).sqrt();
        let peak = self.window.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let loud = level >= self.min_level;
        let midi = if !loud {
            None
        } else {
            self.detect_hz()
                .filter(|hz| (LOWEST_HZ..=HIGHEST_HZ).contains(hz))
                .map(midi_from_hz)
        };
        PitchStep {
            sample,
            midi,
            loud,
            level,
            peak,
        }
    }

    /// McLeod's method on the current window: the frequency, if the window
    /// is clear enough.
    fn detect_hz(&mut self) -> Option<f32> {
        let result = self.internals.buffers.get_real_buffer();
        let result = &mut result.borrow_mut()[..];
        normalized_square_difference(&self.window, &mut self.internals.buffers, result);
        // Periods outside the range we search, in samples.
        let shortest = (RATE as f32 / HIGHEST_HZ).floor() as usize;
        let longest = (RATE as f32 / LOWEST_HZ).ceil() as usize;
        self.peaks.clear();
        for (lag, value) in detect_peaks(result) {
            if (shortest..=longest).contains(&lag) {
                // At lag t the crate's value shrinks to (WINDOW - t) / WINDOW
                // of a perfect match.
                let clarity = value / (1.0 - lag as f32 / WINDOW as f32);
                self.peaks.push((lag, value, clarity));
            }
        }
        let best = self.peaks.iter().map(|p| p.2).fold(0.0, f32::max);
        if best < CLARITY {
            return None;
        }
        let &(lag, value, _) = self.peaks.iter().find(|p| p.2 >= PEAK_PICK * best)?;
        let (period, _) = correct_peak((lag, value), result, PeakCorrection::Quadratic);
        Some(RATE as f32 / period)
    }

    /// The median of the last five results, given for the middle one.
    /// Mostly silence in the five means silence.
    fn filter(&mut self, raw: PitchStep) -> Option<PitchStep> {
        if self.recent.len() == MEDIAN {
            self.recent.remove(0);
        }
        let midi = match (raw.midi, self.last) {
            (Some(midi), Some(last)) => Some(undo_octave_error(midi, last)),
            (midi, _) => midi,
        };
        self.recent.push(PitchStep { midi, ..raw });
        if self.recent.len() < MEDIAN {
            return None;
        }
        let middle = self.recent[MEDIAN / 2];
        let mut voiced: Vec<f32> = self.recent.iter().filter_map(|r| r.midi).collect();
        let midi = if voiced.len() * 2 > MEDIAN && middle.midi.is_some() {
            voiced.sort_by(f32::total_cmp);
            Some(voiced[voiced.len() / 2])
        } else {
            None
        };
        self.last = midi;
        Some(PitchStep { midi, ..middle })
    }
}

/// `midi` moved back to the octave of `last` if it is about a whole number
/// of octaves away from it; otherwise unchanged.
fn undo_octave_error(midi: f32, last: f32) -> f32 {
    let octaves = ((last - midi) / 12.0).round();
    let folded = midi + 12.0 * octaves;
    if octaves != 0.0 && (folded - last).abs() <= OCTAVE_ERROR_WITHIN {
        folded
    } else {
        midi
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone(hz: f32, seconds: f32, amplitude: f32) -> Vec<f32> {
        let count = (seconds * RATE as f32) as usize;
        (0..count)
            .map(|i| amplitude * (TAU * hz * i as f32 / RATE as f32).sin())
            .collect()
    }

    fn analyse(samples: &[f32]) -> Vec<PitchStep> {
        let mut analyzer = PitchAnalyzer::new(DEFAULT_MIN_LEVEL);
        let mut out = Vec::new();
        analyzer.push(samples, &mut out);
        out
    }

    #[test]
    fn note_numbers() {
        assert!((midi_from_hz(440.0) - 69.0).abs() < 1e-5);
        assert!((midi_from_hz(261.6256) - 60.0).abs() < 1e-3);
        assert!((midi_from_hz(880.0) - 81.0).abs() < 1e-5);
    }

    #[test]
    fn a_steady_tone_is_found_every_10_ms() {
        let results = analyse(&tone(220.0, 1.0, 0.3));
        // One step per 480 samples once the window is full, minus the
        // median's start-up.
        let expected = (RATE as usize - WINDOW) / STEP + 1 - (MEDIAN - 1);
        assert_eq!(results.len(), expected);
        for step in &results {
            let midi = step.midi.expect("voiced");
            assert!((midi - 57.0).abs() < 0.1, "{midi}");
        }
        // Results are 10 ms apart.
        assert_eq!(results[1].sample - results[0].sample, STEP as u64);
    }

    #[test]
    fn the_whole_range_is_found() {
        for hz in [70.0, 80.0, 150.0, 330.0, 600.0, 1000.0] {
            let results = analyse(&tone(hz, 0.3, 0.3));
            let midi = results.last().and_then(|r| r.midi).expect("voiced");
            // At the very bottom the window holds under four periods and the
            // estimate is a little high (0.22 semitones at 80 Hz): still well
            // inside Hard's 0.5.
            let allowed = if hz < 100.0 { 0.3 } else { 0.15 };
            assert!((midi - midi_from_hz(hz)).abs() < allowed, "{hz} Hz: {midi}");
        }
    }

    #[test]
    fn a_voice_with_strong_overtones_is_found_at_its_note() {
        // Like a sung vowel: the 2nd and 3rd harmonics louder than the note.
        for hz in [98.0, 196.0, 392.0] {
            let count = RATE as usize / 2;
            let samples: Vec<f32> = (0..count)
                .map(|i| {
                    let t = TAU * hz * i as f32 / RATE as f32;
                    0.1 * t.sin() + 0.2 * (2.0 * t).sin() + 0.15 * (3.0 * t).sin()
                })
                .collect();
            let results = analyse(&samples);
            for step in &results {
                let midi = step.midi.expect("voiced");
                assert!((midi - midi_from_hz(hz)).abs() < 0.15, "{hz} Hz: {midi}");
            }
        }
    }

    #[test]
    fn silence_and_quiet_are_no_voice() {
        assert!(
            analyse(&vec![0.0; RATE as usize / 2])
                .iter()
                .all(|r| r.midi.is_none())
        );
        let quiet = tone(220.0, 0.5, 0.002);
        assert!(analyse(&quiet).iter().all(|r| r.midi.is_none()));
    }

    #[test]
    fn noise_is_no_voice() {
        // A simple pseudo-random noise: no clear pitch.
        let mut state: u32 = 12345;
        let noise: Vec<f32> = (0..RATE / 2)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect();
        let voiced = analyse(&noise).iter().filter(|r| r.midi.is_some()).count();
        assert!(voiced < 3, "{voiced} noise steps had a pitch");
    }

    #[test]
    fn single_jumps_are_filtered_out() {
        let mut analyzer = PitchAnalyzer::new(DEFAULT_MIN_LEVEL);
        let steps = [60.0, 60.0, 72.0, 60.0, 60.0, 60.0];
        let mut out = Vec::new();
        for (i, midi) in steps.iter().enumerate() {
            let raw = PitchStep {
                sample: i as u64,
                midi: Some(*midi),
                loud: true,
                level: 0.1,
                peak: 0.2,
            };
            out.extend(analyzer.filter(raw));
        }
        assert!(out.iter().all(|r| r.midi == Some(60.0)), "{out:?}");
        // Given for the middle of the five.
        assert_eq!(out[0].sample, 2);
    }

    #[test]
    fn a_few_steps_an_octave_off_are_moved_back() {
        let mut analyzer = PitchAnalyzer::new(DEFAULT_MIN_LEVEL);
        // Three steps in a row on the octave above would win the median.
        let steps = [
            60.0, 60.0, 60.0, 60.0, 60.0, 72.2, 72.1, 71.9, 60.0, 60.0, 60.0,
        ];
        let mut out = Vec::new();
        for (i, midi) in steps.iter().enumerate() {
            let raw = PitchStep {
                sample: i as u64,
                midi: Some(*midi),
                loud: true,
                level: 0.1,
                peak: 0.2,
            };
            out.extend(analyzer.filter(raw));
        }
        for r in &out {
            let midi = r.midi.expect("voiced");
            assert!((midi - 60.0).abs() < 0.25, "{out:?}");
        }
    }

    #[test]
    fn only_octave_errors_are_undone() {
        assert_eq!(undo_octave_error(72.0, 60.0), 60.0);
        assert_eq!(undo_octave_error(47.5, 60.0), 59.5);
        assert_eq!(undo_octave_error(84.0, 60.0), 60.0);
        // A fifth up is a real change of note.
        assert_eq!(undo_octave_error(67.0, 60.0), 67.0);
        // So is a semitone.
        assert_eq!(undo_octave_error(61.0, 60.0), 61.0);
    }

    /// SPEC section 13: the generated test song is a perfect singer. Every
    /// pitched note's tone must be heard at that note's pitch.
    #[test]
    fn the_test_song_is_sung_perfectly() {
        let generated = crate::testsong::generate(false);
        let song = crate::song::parse(generated.text.as_bytes())
            .expect("parses")
            .song;
        let mut analyzer = PitchAnalyzer::new(DEFAULT_MIN_LEVEL);
        let mut steps = Vec::new();
        analyzer.push(&generated.samples, &mut steps);
        let at = |s: f64| {
            steps
                .iter()
                .min_by(|a, b| {
                    let ta = a.sample as f64 / f64::from(RATE);
                    let tb = b.sample as f64 / f64::from(RATE);
                    (ta - s).abs().total_cmp(&(tb - s).abs())
                })
                .copied()
        };
        let mut checked = 0;
        for note in song.voices[0].lines.iter().flat_map(|l| &l.notes) {
            if !note.kind.uses_pitch() {
                continue;
            }
            let start = crate::song::timing::beat_to_seconds(&song, f64::from(note.start_beat));
            let end = crate::song::timing::beat_to_seconds(&song, f64::from(note.end_beat()));
            // The middle of the note: the window lies fully inside it.
            let step = at((start + end) / 2.0).expect("results");
            let midi = step.midi.expect("voiced in the middle of a note");
            assert!(
                (midi - (60.0 + note.pitch as f32)).abs() < 0.2,
                "note at beat {}: heard {midi}, wanted {}",
                note.start_beat,
                60 + note.pitch
            );
            checked += 1;
        }
        assert!(checked > 40, "{checked}");
        // Between lines there is silence.
        let gap = crate::song::timing::beat_to_seconds(&song, 34.0);
        assert_eq!(at(gap).and_then(|s| s.midi), None);
    }

    #[test]
    fn note_names() {
        assert_eq!(note_name(69.0), "A4");
        assert_eq!(note_name(60.2), "C4");
        assert_eq!(note_name(56.6), "A3");
        assert_eq!(note_name(61.0), "C#4");
    }

    #[test]
    fn octaves_fold_toward_the_target() {
        assert_eq!(nearest_octave(-12.0, 0.0), 0.0);
        assert_eq!(nearest_octave(-11.0, 0.0), 1.0);
        assert_eq!(nearest_octave(5.0, 0.0), 5.0);
        assert_eq!(nearest_octave(7.0, 0.0), -5.0);
        assert_eq!(nearest_octave(14.5, 2.0), 2.5);
    }
}
