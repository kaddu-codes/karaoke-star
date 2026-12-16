//! "Test mics" in Settings › Microphones: beeps through the speakers, heard
//! by every open mic, give each mic's delay, whether it reads pitch right,
//! and whether it overloads. Pure: the signal and the analysis; the
//! settings screen plays it and collects what the mics heard.
//!
//! The beeps go through the same playback as a song, so the delay found is
//! exactly the "Mic delay" a song needs: what the mic and the system add
//! beyond what the audio clock already accounts for.
//!
//! **When a beep starts.** The pitch detector measures loudness over a
//! window of 2048 samples, given for the window's middle. While a beep
//! fills the window, its energy (loudness squared) rises in a straight
//! line, from nothing to full in one window. So where the energy crosses a
//! share of the full, between two steps, says when the beep started. A
//! low share (0.4 of the loudness, 0.16 of the energy) uses the first
//! milliseconds, before the room's echoes add to it.

use std::f64::consts::TAU;

use crate::audio::pitch::WINDOW;

/// Samples per second of the signal.
pub const RATE: u32 = 48_000;
/// Quiet before the first beep: how loud the room is.
const LEAD_S: f64 = 1.0;
const BEEPS: usize = 12;
const SPACING_S: f64 = 1.0;
const BEEP_S: f64 = 0.3;
/// Fade in and out, so the beeps don't click.
const RAMP_S: f64 = 0.005;
const AMPLITUDE: f64 = 0.5;
/// Where the start is read: this share of the beep's top loudness.
const ONSET: f32 = 0.4;
/// The notes, over the singing range: C3 to E5.
const NOTES: [f32; 6] = [48.0, 57.0, 64.0, 69.0, 76.0, 60.0];
/// The longest delay looked for. A beep heard later belongs to no beep.
pub const MOST_DELAY_S: f64 = 0.5;
/// Slightly early still counts: the system's own estimate can be off.
const EARLIEST_S: f64 = -0.05;
/// A beep must be this much louder than the room (RMS 6x, 16 dB), so its
/// start stands clear of the noise.
const ABOVE_ROOM: f32 = 6.0;
/// ... and louder than this at all (-54 dB).
const QUIETEST: f32 = 0.002;
/// Below this the beeps are heard, but faintly (-34 dB).
const FAINT: f32 = 0.02;
/// A sample this close to full scale is clipped.
const CLIPPED: f32 = 0.99;
/// Overloaded when this share of the beeps' steps clip.
const CLIPPED_SHARE: f32 = 0.1;
/// Within this many cents is in tune.
pub const IN_TUNE_CENTS: i32 = 15;
/// Delays spread wider than this (between the middle half) are unsteady.
const UNSTEADY_MS: i32 = 25;

/// One beep, in seconds from the start of the signal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beep {
    pub start_s: f64,
    pub midi: f32,
}

pub fn beeps() -> Vec<Beep> {
    (0..BEEPS)
        .map(|i| Beep {
            start_s: LEAD_S + i as f64 * SPACING_S,
            midi: NOTES[i % NOTES.len()],
        })
        .collect()
}

/// How long the signal is: the last beep, the longest delay and a moment.
pub fn length_s() -> f64 {
    LEAD_S + (BEEPS - 1) as f64 * SPACING_S + BEEP_S + MOST_DELAY_S + 0.5
}

fn hz(midi: f32) -> f64 {
    440.0 * 2f64.powf((f64::from(midi) - 69.0) / 12.0)
}

/// The signal, mono at `RATE`. `shift` multiplies every pitch: 1.0 for the
/// real test, other values for tests of a mic that reads pitch wrong.
pub fn samples_shifted(shift: f64) -> Vec<f32> {
    let count = (length_s() * f64::from(RATE)) as usize;
    let mut out = vec![0.0; count];
    for beep in beeps() {
        let first = (beep.start_s * f64::from(RATE)) as usize;
        let length = (BEEP_S * f64::from(RATE)) as usize;
        let ramp = RAMP_S * f64::from(RATE);
        let step = TAU * hz(beep.midi) * shift / f64::from(RATE);
        for i in 0..length {
            let edge = (i as f64).min((length - i) as f64);
            let fade = (edge / ramp).min(1.0);
            if let Some(slot) = out.get_mut(first + i) {
                *slot = (AMPLITUDE * fade * (step * i as f64).sin()) as f32;
            }
        }
    }
    out
}

pub fn samples() -> Vec<f32> {
    samples_shifted(1.0)
}

/// One step of what a mic heard, timed on the song clock with no mic
/// delay taken off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub song_s: f64,
    pub midi: Option<f32>,
    /// RMS, 0 to 1.
    pub level: f32,
    /// The loudest sample, 0 to 1.
    pub peak: f32,
}

/// What the test found for one mic.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Report {
    pub heard: usize,
    pub beeps: usize,
    /// How late the mic hears; `None` when too few beeps were heard.
    pub delay_ms: Option<i32>,
    /// The delays varied more than they should.
    pub unsteady: bool,
    /// How far off the notes it reads, in cents (100 to a semitone);
    /// `None` when it found too few pitches.
    pub cents: Option<i32>,
    /// It clipped: too loud for the mic's gain.
    pub overloaded: bool,
    /// The beeps were faint: speakers up or the mic closer.
    pub faint: bool,
}

impl Report {
    /// Enough was heard for the delay to be used.
    pub fn usable(&self) -> bool {
        self.delay_ms.is_some()
    }
}

/// What one beep showed.
struct Found {
    delay_s: f64,
    cents: Option<f32>,
    top: f32,
    steps: usize,
    clipped: usize,
}

/// Each mic's report from what it heard (sorted by time).
pub fn analyse(steps: &[Step]) -> Report {
    let beeps = beeps();
    let mut room: Vec<f32> = steps
        .iter()
        .filter(|s| (0.2..LEAD_S - 0.1).contains(&s.song_s))
        .map(|s| s.level)
        .collect();
    room.sort_by(f32::total_cmp);
    let room = room.get(room.len() / 2).copied().unwrap_or(0.0);
    let found: Vec<Found> = beeps
        .iter()
        .filter_map(|beep| find(steps, beep, room))
        .collect();

    let mut report = Report {
        heard: found.len(),
        beeps: beeps.len(),
        ..Report::default()
    };
    if found.len() * 2 < beeps.len() {
        return report;
    }
    let mut delays: Vec<f64> = found.iter().map(|f| f.delay_s).collect();
    delays.sort_by(f64::total_cmp);
    report.delay_ms = Some((median(&delays) * 1000.0).round() as i32);
    let quarter = delays.len() / 4;
    let spread = delays[delays.len() - 1 - quarter] - delays[quarter];
    report.unsteady = (spread * 1000.0).round() as i32 > UNSTEADY_MS;

    let mut cents: Vec<f64> = found
        .iter()
        .filter_map(|f| f.cents.map(f64::from))
        .collect();
    if cents.len() * 2 >= found.len() {
        cents.sort_by(f64::total_cmp);
        report.cents = Some(median(&cents).round() as i32);
    }
    let steps: usize = found.iter().map(|f| f.steps).sum();
    let clipped: usize = found.iter().map(|f| f.clipped).sum();
    report.overloaded = clipped as f32 > CLIPPED_SHARE * steps.max(1) as f32;
    let mut tops: Vec<f64> = found.iter().map(|f| f64::from(f.top)).collect();
    tops.sort_by(f64::total_cmp);
    report.faint = (median(&tops) as f32) < FAINT;
    report
}

fn median(sorted: &[f64]) -> f64 {
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

/// Where one beep starts in what the mic heard, and what it showed.
fn find(steps: &[Step], beep: &Beep, room: f32) -> Option<Found> {
    let from = beep.start_s + EARLIEST_S - 0.05;
    let to = beep.start_s + MOST_DELAY_S + BEEP_S;
    let first = steps.partition_point(|s| s.song_s < from);
    let last = steps.partition_point(|s| s.song_s < to);
    let near = steps.get(first..last)?;
    let top = near.iter().map(|s| s.level).fold(0.0, f32::max);
    if top < QUIETEST || top < room * ABOVE_ROOM {
        return None;
    }
    let threshold = top * ONSET;
    // The first crossing that stays loud for 50 ms: a beep, not a knock.
    let at = (1..near.len()).find(|&i| {
        near[i - 1].level < threshold
            && near[i].level >= threshold
            && near[i..].iter().take(5).all(|s| s.level >= 0.4 * top)
    })?;
    let (before, after) = (near[at - 1], near[at]);
    let energy = |level: f32| f64::from(level * level);
    let share =
        (energy(threshold) - energy(before.level)) / (energy(after.level) - energy(before.level));
    let crossed_s = before.song_s + share * (after.song_s - before.song_s);
    // The window's middle at that moment, back to where the window began
    // to fill, then on by how full it was. The fade-in brings the energy
    // in as if the beep started 2/3 of the way through it.
    let window_s = WINDOW as f64 / f64::from(RATE);
    let full = f64::from(ONSET * ONSET);
    let start_s = crossed_s - window_s / 2.0 - full * window_s - RAMP_S * 2.0 / 3.0 + window_s;
    let delay_s = start_s - beep.start_s;
    if !(EARLIEST_S..=MOST_DELAY_S).contains(&delay_s) {
        return None;
    }

    // The steady part: pitch and clipping.
    let steady = near
        .iter()
        .filter(|s| (start_s + 0.06..start_s + BEEP_S - 0.04).contains(&s.song_s));
    let mut pitches: Vec<f64> = Vec::new();
    let (mut count, mut clipped) = (0, 0);
    for s in steady {
        count += 1;
        if s.peak >= CLIPPED {
            clipped += 1;
        }
        if let Some(midi) = s.midi {
            let off = f64::from(midi - beep.midi);
            // An octave off is the detector, not the mic.
            pitches.push(off - 12.0 * (off / 12.0).round());
        }
    }
    let cents = (pitches.len() * 2 >= count.max(1)).then(|| {
        pitches.sort_by(f64::total_cmp);
        (median(&pitches) * 100.0) as f32
    });
    Some(Found {
        delay_s,
        cents,
        top,
        steps: count,
        clipped,
    })
}

/// What a mic would hear of the beeps, `delay_s` late, at `gain`: for
/// tests elsewhere.
#[cfg(test)]
pub fn heard_for_tests(delay_s: f64, gain: f32) -> Vec<Step> {
    tests::heard(&samples(), delay_s, gain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::pitch::{DEFAULT_MIN_LEVEL, PitchAnalyzer, PitchStep};

    /// What a mic would hear: the signal `delay_s` late, at `gain`, with a
    /// little noise, clipped at full scale like a real converter.
    pub(super) fn heard(signal: &[f32], delay_s: f64, gain: f32) -> Vec<Step> {
        let lead = (delay_s * f64::from(RATE)) as usize;
        let mut noise = 12345u32;
        let recorded: Vec<f32> = std::iter::repeat_n(0.0, lead)
            .chain(signal.iter().copied())
            .map(|s| {
                noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let n = (noise >> 16) as f32 / 65536.0 - 0.5;
                (s * gain + n * 0.002).clamp(-1.0, 1.0)
            })
            .collect();
        let mut analyzer = PitchAnalyzer::new(DEFAULT_MIN_LEVEL);
        let mut out: Vec<PitchStep> = Vec::new();
        analyzer.push(&recorded, &mut out);
        out.iter()
            .map(|p| Step {
                song_s: p.sample as f64 / f64::from(RATE),
                midi: p.midi,
                level: p.level,
                peak: p.peak,
            })
            .collect()
    }

    #[test]
    fn the_delay_is_found_to_a_few_ms() {
        for delay_ms in [0, 37, 120, 260, 450] {
            let report = analyse(&heard(&samples(), f64::from(delay_ms) / 1000.0, 0.5));
            assert_eq!(report.heard, BEEPS, "at {delay_ms} ms");
            let found = report.delay_ms.expect("heard");
            assert!(
                (found - delay_ms).abs() <= 2,
                "{delay_ms} ms found as {found}"
            );
            assert!(!report.unsteady && !report.overloaded && !report.faint);
            assert_eq!(report.cents.map(|c| c.abs() <= 5), Some(true));
        }
    }

    #[test]
    fn a_room_echo_moves_it_only_a_little() {
        // Two reflections, 40% after 7 ms and 25% after 23 ms.
        let dry = samples();
        let mut wet = dry.clone();
        for (after_ms, strength) in [(7, 0.4), (23, 0.25)] {
            let lag = after_ms * RATE as usize / 1000;
            for i in lag..wet.len() {
                wet[i] += dry[i - lag] * strength;
            }
        }
        let found = analyse(&heard(&wet, 0.1, 0.4)).delay_ms.expect("heard");
        assert!((found - 100).abs() <= 6, "{found}");
    }

    #[test]
    fn a_mic_at_the_wrong_rate_reads_sharp() {
        // Sound recorded at 44.1 kHz but read as 48 kHz: every note is
        // 48/44.1 higher, 147 cents.
        let report = analyse(&heard(&samples_shifted(48.0 / 44.1), 0.1, 0.5));
        let cents = report.cents.expect("pitches");
        assert!((cents - 147).abs() <= 5, "{cents}");
    }

    #[test]
    fn clipping_shows_as_overloaded_and_faint_beeps_as_faint() {
        let loud = analyse(&heard(&samples(), 0.1, 6.0));
        assert!(loud.overloaded);
        assert!(loud.usable());
        let faint = analyse(&heard(&samples(), 0.1, 0.02));
        assert!(faint.faint && !faint.overloaded);
        assert!(faint.usable());
    }

    #[test]
    fn silence_or_headphones_give_no_delay() {
        let report = analyse(&heard(&vec![0.0; samples().len()], 0.0, 1.0));
        assert_eq!(report.heard, 0);
        assert!(!report.usable());
        assert_eq!(
            analyse(&[]),
            Report {
                beeps: BEEPS,
                ..Report::default()
            }
        );
    }

    #[test]
    fn the_signal_has_room_for_the_longest_delay() {
        let last = beeps().last().map_or(0.0, |b| b.start_s);
        assert!(last + MOST_DELAY_S + BEEP_S < length_s());
        const { assert!(SPACING_S > MOST_DELAY_S + BEEP_S) };
    }
}
