//! Finds the beat in music as it is decoded, so the menus can pulse to what
//! is really heard. Song files can't say where it is: their BPM is usually
//! twice the tempo, and GAP marks the first sung note, not a downbeat.
//! Pure: samples in, song times out.
//!
//! Every 10 ms it measures how sharply the sound rises, in the bass and
//! overall. Once a second it looks at the last 8 seconds of that: the
//! tempo is the repeat (between 70 and 180 BPM) that matches the rises
//! best, preferring about 120; the phase is where that grid of beats lands
//! on the most rises. Music without a clear beat gives no grid.

use crate::media::audio::{OUTPUT_CHANNELS, OUTPUT_RATE};

/// Samples per measurement: 10 ms.
const HOP: usize = OUTPUT_RATE as usize / 100;
const HOPS_PER_S: f64 = 100.0;
/// The bass filter's corner, in Hz.
const BASS_HZ: f32 = 150.0;
/// Seconds of rises looked at.
const WINDOW: usize = 800;
/// Look again after this many measurements.
const EVERY: usize = 100;
/// Fewer than this and there is too little to go on.
const LEAST: usize = 600;
/// Beat lengths looked at, in measurements: 180 to 70 BPM.
const SHORTEST: usize = 33;
const LONGEST: usize = 86;
/// The preferred beat length (120 BPM) and how strongly it is preferred
/// (in octaves: a wider spread prefers less).
/// Longer than this (80 BPM) is checked for being half the tempo.
const SLOW: usize = 75;
/// Longer than this (100 BPM) is checked for being two thirds of it.
const THIRDS: usize = 60;
const PREFERRED: f64 = 50.0;
const SPREAD_OCTAVES: f64 = 0.9;
/// How much the best repeat must stand out from the rises' own energy
/// for there to be a beat at all.
const CLEAR: f32 = 0.05;
/// Rises smaller than this (dB) are a held sound wobbling, not a beat.
const LEAST_RISE_DB: f32 = 1.0;
/// A whole song's beats count only if this share of them are evenly apart.
const LEAST_STEADY: f32 = 0.8;
/// How strongly the whole-song tracker keeps beats one beat length apart.
const TIGHTNESS: f32 = 100.0;
/// Quieter than this (dBFS) counts as silence.
const SILENCE_DB: f32 = -70.0;

/// A grid of beats: one at `at_s`, and every `period_s` before and after.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    pub period_s: f64,
    pub at_s: f64,
}

impl Beat {
    /// The last beat at or before `t`.
    pub fn last_before(&self, t: f64) -> f64 {
        self.at_s + ((t - self.at_s) / self.period_s).floor() * self.period_s
    }
}

/// How sharply the sound rises every 10 ms, in the bass and overall: what
/// both the live finder and the whole-song tracker work from.
pub struct Rises {
    /// Two one-pole low-pass filters in a row, and their coefficient.
    low: [f32; 2],
    coefficient: f32,
    /// The energy (bass, all), smoothed over about 10 ms, and how fast.
    energy: [f32; 2],
    smoothing: f32,
    count: usize,
    /// Last measurement's levels in dB (bass, all).
    levels: [f32; 2],
    start_frame: u64,
    /// Measurements made so far.
    measured: u64,
}

impl Rises {
    /// Starting at song frame `frame` (48 kHz).
    pub fn new(frame: u64) -> Rises {
        Rises {
            low: [0.0; 2],
            coefficient: 1.0 - (-std::f32::consts::TAU * BASS_HZ / OUTPUT_RATE as f32).exp(),
            energy: [0.0; 2],
            smoothing: 1.0 - (-1.0 / (0.01 * OUTPUT_RATE as f32)).exp(),
            count: 0,
            levels: [SILENCE_DB; 2],
            start_frame: frame,
            measured: 0,
        }
    }

    /// Takes interleaved stereo samples; adds a rise for each 10 ms
    /// completed to `out`.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        for frame in samples.chunks(OUTPUT_CHANNELS) {
            let mono = frame.iter().sum::<f32>() / frame.len() as f32;
            self.low[0] += self.coefficient * (mono - self.low[0]);
            self.low[1] += self.coefficient * (self.low[0] - self.low[1]);
            let k = self.smoothing;
            self.energy[0] += k * (self.low[1] * self.low[1] - self.energy[0]);
            self.energy[1] += k * (mono * mono - self.energy[1]);
            self.count += 1;
            if self.count == HOP {
                self.count = 0;
                let mut rise = 0.0;
                for (level, energy) in self.levels.iter_mut().zip(&self.energy) {
                    let db = (10.0 * (energy + 1e-12).log10()).max(SILENCE_DB);
                    rise += (db - *level - LEAST_RISE_DB).max(0.0);
                    *level = db;
                }
                // The first has nothing before it to rise from.
                out.push(if self.measured == 0 { 0.0 } else { rise });
                self.measured += 1;
            }
        }
    }

    /// Where measurement `index` (from the start) begins, in song seconds.
    pub fn time_of(&self, index: u64) -> f64 {
        (self.start_frame + index * HOP as u64) as f64 / f64::from(OUTPUT_RATE)
    }
}

/// Finds the beat as music plays, from the last 8 seconds.
pub struct BeatFinder {
    rises: Rises,
    /// The last `WINDOW` rises, oldest first.
    window: Vec<f32>,
    fresh: Vec<f32>,
    /// Measurements since the last look.
    since: usize,
    /// The beat found last, to keep to.
    last: Option<Beat>,
}

impl BeatFinder {
    /// Starting at song frame `frame` (48 kHz).
    pub fn new(frame: u64) -> BeatFinder {
        BeatFinder {
            rises: Rises::new(frame),
            window: Vec::with_capacity(WINDOW + 1),
            fresh: Vec::new(),
            since: 0,
            last: None,
        }
    }

    /// Takes interleaved stereo samples. Returns the beat when it has
    /// looked again (about once a second); `None` in between, or when there
    /// is no clear beat.
    pub fn push(&mut self, samples: &[f32]) -> Option<Beat> {
        self.fresh.clear();
        self.rises.push(samples, &mut self.fresh);
        let first = self.rises.measured - self.fresh.len() as u64;
        let mut found = None;
        for (k, &rise) in self.fresh.iter().enumerate() {
            if self.window.len() == WINDOW {
                self.window.remove(0);
            }
            self.window.push(rise);
            self.since += 1;
            if self.since < EVERY || self.window.len() < LEAST {
                continue;
            }
            self.since = 0;
            let newest_s = self.rises.time_of(first + k as u64);
            let keep = self.last.map(|beat| beat.period_s * HOPS_PER_S);
            if let Some(beat) = find(&self.window, newest_s, keep) {
                let beat = settle(self.last, beat);
                self.last = Some(beat);
                found = Some(beat);
            }
        }
        found
    }
}

/// The beat to show, from the last one and one just found: a tempo close
/// to the last moves the grid only part of the way, so the pulse doesn't
/// jump about. Pure.
pub fn settle(last: Option<Beat>, found: Beat) -> Beat {
    let Some(last) = last else { return found };
    if (found.period_s / last.period_s - 1.0).abs() > 0.05 {
        return found;
    }
    // The last grid's beat nearest the new one, and how far apart.
    let near = last.last_before(found.at_s + last.period_s / 2.0);
    let apart = found.at_s - near;
    Beat {
        period_s: 0.7 * last.period_s + 0.3 * found.period_s,
        at_s: near + 0.35 * apart,
    }
}

/// The beat in `rises` (one per 10 ms, the newest at `newest_s`). `keep`:
/// the beat length found last, in measurements, kept while it still
/// matches nearly as well (so the tempo doesn't flip to its half). Pure.
pub fn find(rises: &[f32], newest_s: f64, keep: Option<f64>) -> Option<Beat> {
    let n = rises.len();
    let period = tempo(rises, keep)?;
    // Where the grid lands on the most rises, counting back from the
    // newest, the recent ones counting most.
    let steps = (n as f64 / period).floor() as usize;
    let offsets = (period.ceil() as usize).max(1);
    let land = |offset: usize| -> f32 {
        (0..steps)
            .filter_map(|k| {
                let back = offset as f64 + k as f64 * period;
                let at = (n - 1) as f64 - back;
                (at >= 0.0).then(|| {
                    let i = at.round() as usize;
                    let weight = 1.0 - 0.5 * k as f32 / steps as f32;
                    rises[i] * weight
                })
            })
            .sum()
    };
    let offset = (0..offsets).max_by(|&a, &b| land(a).total_cmp(&land(b)))?;
    Some(Beat {
        period_s: period / HOPS_PER_S,
        at_s: newest_s - offset as f64 / HOPS_PER_S,
    })
}

/// The beat length in `rises`, in measurements (fractional), if there is
/// a clear one. `keep`: as for `find`. Pure.
pub fn tempo(rises: &[f32], keep: Option<f64>) -> Option<f64> {
    let n = rises.len();
    if n < 2 * LONGEST {
        return None;
    }
    let mean = rises.iter().sum::<f32>() / n as f32;
    let centred: Vec<f32> = rises.iter().map(|r| r - mean).collect();
    let power: f32 = centred.iter().map(|c| c * c).sum::<f32>() / n as f32;
    if power <= 1e-6 {
        return None;
    }
    // How well the rises match themselves shifted by each beat length,
    // with a lean towards 120 BPM.
    let mut matches = vec![0.0f32; LONGEST + 2];
    for (lag, slot) in matches.iter_mut().enumerate().skip(SHORTEST - 1) {
        let pairs = n - lag;
        let sum: f32 = (0..pairs).map(|i| centred[i] * centred[i + lag]).sum();
        *slot = sum / pairs as f32 / power;
    }
    let lean = |lag: f64| {
        let octaves = (lag / PREFERRED).log2() / SPREAD_OCTAVES;
        (-0.5 * octaves * octaves).exp() as f32
    };
    let mut best = (SHORTEST..=LONGEST).max_by(|&a, &b| {
        let score = |lag: usize| matches[lag] * lean(lag as f64);
        score(a).total_cmp(&score(b))
    })?;
    // The lean picks the hill; its top is where the match is best.
    while best < LONGEST && matches[best + 1] > matches[best] {
        best += 1;
    }
    while best > SHORTEST && matches[best - 1] > matches[best] {
        best -= 1;
    }
    if matches[best] < CLEAR {
        return None;
    }
    if let Some(keep) = keep {
        let near = (keep.round() as usize).clamp(SHORTEST + 2, LONGEST - 2);
        let kept = (near - 2..=near + 2).max_by(|&a, &b| matches[a].total_cmp(&matches[b]));
        if let Some(kept) = kept
            && matches[kept] >= 0.85 * matches[best]
        {
            best = kept;
        }
    }
    // Slower than 80 BPM is more often half the tempo: take the double
    // when it matches too.
    if best > SLOW {
        let half = best / 2;
        let double = (half - 1..=half + 1).max_by(|&a, &b| matches[a].total_cmp(&matches[b]));
        if let Some(double) = double
            && matches[double] >= 0.5 * matches[best]
        {
            best = double;
        }
    }
    // Slower than 100 BPM may be two thirds of the tempo (a rhythm in
    // threes): take the faster when it matches nearly as well.
    if best > THIRDS {
        let two_thirds = best * 2 / 3;
        let faster =
            (two_thirds - 1..=two_thirds + 1).max_by(|&a, &b| matches[a].total_cmp(&matches[b]));
        if let Some(faster) = faster
            && matches[faster] >= 0.6 * matches[best]
        {
            best = faster;
        }
    }
    // Between measurements: the top of a parabola through the three.
    let (a, b, c) = (matches[best - 1], matches[best], matches[best + 1]);
    let bend = a - 2.0 * b + c;
    let shift = if bend < 0.0 {
        (0.5 * (a - c) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some(best as f64 + f64::from(shift))
}

/// Every beat of a whole song, from its `rises` (measured from the start),
/// in seconds: empty without a clear beat. Each beat sits on a strong rise
/// and close to one beat length after the one before (dynamic programming,
/// as in Ellis 2007), so a song that drifts a little stays in step. Pure.
pub fn track(rises: &[f32]) -> Vec<f32> {
    // The whole song's tempo, else its stretches' (a band that drifts, or
    // a whole that matches best at a related tempo): the first whose beats
    // come out steady. A beat that wanders isn't the beat: no pulse rather
    // than a wrong one.
    for period in [tempo(rises, None), tempo_in_stretches(rises)]
        .into_iter()
        .flatten()
    {
        let beats = track_at(rises, period);
        if steadiness(&beats) >= LEAST_STEADY {
            return beats;
        }
    }
    Vec::new()
}

/// Every beat, with beats about `period` measurements apart.
fn track_at(rises: &[f32], period: f64) -> Vec<f32> {
    let n = rises.len();
    let mean = rises.iter().sum::<f32>() / n as f32;
    let spread = (rises.iter().map(|r| (r - mean).powi(2)).sum::<f32>() / n as f32).sqrt();
    if spread <= 0.0 {
        return Vec::new();
    }
    let period = period as f32;
    let (shortest, longest) = (
        (period / 2.0).round() as usize,
        (period * 2.0).round() as usize,
    );
    let mut score = vec![0.0f32; n];
    let mut before: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        let mut best: Option<(f32, usize)> = None;
        if i >= shortest {
            let from = i.saturating_sub(longest);
            for (m, &earlier) in score.iter().enumerate().take(i - shortest + 1).skip(from) {
                let off = ((i - m) as f32 / period).ln();
                let value = earlier - TIGHTNESS * off * off;
                if best.is_none_or(|(b, _)| value > b) {
                    best = Some((value, m));
                }
            }
        }
        score[i] = rises[i] / spread + best.map_or(0.0, |(b, _)| b.max(0.0));
        before[i] = best.filter(|(b, _)| *b > 0.0).map(|(_, m)| m);
    }
    // The chain ends on the best of the last beat length.
    let tail = n.saturating_sub(period.ceil() as usize);
    let Some(mut at) = (tail..n).max_by(|&a, &b| score[a].total_cmp(&score[b])) else {
        return Vec::new();
    };
    let mut beats = vec![at];
    while let Some(previous) = before[at] {
        beats.push(previous);
        at = previous;
    }
    beats.reverse();
    beats
        .iter()
        .map(|&i| i as f32 / HOPS_PER_S as f32)
        .collect()
}

/// The share of gaps between `beats` within 8% of the usual gap.
fn steadiness(beats: &[f32]) -> f32 {
    let mut gaps: Vec<f32> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    if gaps.is_empty() {
        return 0.0;
    }
    gaps.sort_by(f32::total_cmp);
    let usual = gaps[gaps.len() / 2];
    let steady = gaps
        .iter()
        .filter(|g| (*g / usual - 1.0).abs() < 0.08)
        .count();
    steady as f32 / gaps.len() as f32
}

/// The tempo of a song that drifts (a band without a click): the middle
/// of the tempos of its 8-second stretches, if most of them have one.
fn tempo_in_stretches(rises: &[f32]) -> Option<f64> {
    let stretches: Vec<&[f32]> = rises.chunks(WINDOW).filter(|c| c.len() >= LEAST).collect();
    let mut found: Vec<f64> = stretches.iter().filter_map(|c| tempo(c, None)).collect();
    if found.len() * 2 < stretches.len() || found.is_empty() {
        return None;
    }
    found.sort_by(f64::total_cmp);
    Some(found[found.len() / 2])
}

/// The last of `beats` (sorted seconds) at or before `t`.
pub fn last_of(beats: &[f32], t: f64) -> Option<f64> {
    let after = beats.partition_point(|&b| f64::from(b) <= t);
    after.checked_sub(1).map(|i| f64::from(beats[i]))
}

/// How strongly the beat at `beat_s` is still felt at `t`: 1 on it, gone
/// after `fade_s`.
pub fn felt(beat_s: f64, t: f64, fade_s: f64) -> f32 {
    let since = t - beat_s;
    if !(0.0..fade_s).contains(&since) {
        return 0.0;
    }
    let left = 1.0 - (since / fade_s) as f32;
    left * left
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = OUTPUT_RATE as f64;

    /// Music: a kick (a falling 60 Hz thump) every `beat_s` from `first_s`,
    /// a hi-hat (noise) between them, and a held bass note under it all.
    fn music(seconds: f64, beat_s: f64, first_s: f64) -> Vec<f32> {
        let frames = (seconds * RATE) as usize;
        let mut seed = 1u32;
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = i as f64 / RATE;
            let beat = (t - first_s).rem_euclid(beat_s);
            let kick = (-beat / 0.08).exp() * (std::f64::consts::TAU * 60.0 * beat).sin();
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = f64::from(seed) / f64::from(u32::MAX) - 0.5;
            let off = (beat + beat_s / 2.0) % beat_s;
            let hat = (-off / 0.02).exp() * noise * 0.4;
            let bass = 0.1 * (std::f64::consts::TAU * 80.0 * t).sin();
            let s = (0.6 * kick + hat + bass) as f32;
            out.extend([s, s]);
        }
        out
    }

    fn last_beat(samples: &[f32], start_frame: u64) -> Option<Beat> {
        let mut finder = BeatFinder::new(start_frame);
        let mut last = None;
        // In uneven pieces, as a decoder gives them.
        for piece in samples.chunks(2 * 1153) {
            if let Some(beat) = finder.push(piece) {
                last = Some(beat);
            }
        }
        last
    }

    #[test]
    fn finds_the_tempo_and_where_the_beats_fall() {
        for (beat_s, first_s) in [(0.5, 0.1), (60.0 / 130.0, 0.3), (60.0 / 90.0, 0.0)] {
            let Some(beat) = last_beat(&music(10.0, beat_s, first_s), 0) else {
                panic!("no beat at {beat_s}");
            };
            assert!((beat.period_s - beat_s).abs() < 0.01, "{beat_s}: {beat:?}");
            // A beat of the grid lands within 20 ms of a kick.
            let t = beat.last_before(9.0);
            let off = (t - first_s).rem_euclid(beat_s);
            let off = off.min(beat_s - off);
            assert!(off < 0.02, "{beat_s}: {beat:?}, off by {off}");
        }
    }

    #[test]
    fn times_count_from_the_start_frame() {
        let Some(beat) = last_beat(&music(8.0, 0.5, 0.0), 48_000 * 100) else {
            panic!("no beat");
        };
        let off = (beat.last_before(107.0) - 100.0).rem_euclid(0.5);
        assert!(off.min(0.5 - off) < 0.02, "{beat:?}");
    }

    #[test]
    fn steady_sound_and_silence_have_no_beat() {
        let tone: Vec<f32> = (0..48_000 * 10)
            .flat_map(|i| {
                let s = 0.3 * (std::f64::consts::TAU * 70.0 * i as f64 / RATE).sin() as f32;
                [s, s]
            })
            .collect();
        assert_eq!(last_beat(&tone, 0), None);
        assert_eq!(last_beat(&vec![0.0; 48_000 * 20], 0), None);
    }

    #[test]
    fn a_whole_song_gets_every_beat() {
        let samples = music(12.0, 60.0 / 125.0, 0.2);
        let mut rises = Rises::new(0);
        let mut all = Vec::new();
        rises.push(&samples, &mut all);
        let beats = track(&all);
        let beat_s = 60.0 / 125.0;
        assert!(beats.len() >= 22, "{}", beats.len());
        for b in &beats {
            let off = (f64::from(*b) - 0.2).rem_euclid(beat_s);
            assert!(off.min(beat_s - off) < 0.025, "{b}");
        }
        assert_eq!(last_of(&beats, 0.0), None);
        let near = last_of(&beats, 6.0).unwrap_or(0.0);
        assert!(6.0 - near < beat_s, "{near}");
        let silent = vec![0.0; 2000];
        assert!(track(&silent).is_empty());
    }

    #[test]
    fn a_close_beat_moves_the_grid_part_way() {
        let last = Beat {
            period_s: 0.5,
            at_s: 10.0,
        };
        let found = Beat {
            period_s: 0.5,
            at_s: 11.1,
        };
        let beat = settle(Some(last), found);
        assert!((beat.at_s - 11.035).abs() < 1e-9, "{beat:?}");
        // A new tempo is taken as it is.
        let faster = Beat {
            period_s: 0.4,
            at_s: 11.1,
        };
        assert_eq!(settle(Some(last), faster), faster);
    }

    #[test]
    fn the_grid_and_the_fade() {
        let beat = Beat {
            period_s: 0.5,
            at_s: 10.2,
        };
        assert!((beat.last_before(10.3) - 10.2).abs() < 1e-9);
        assert!((beat.last_before(11.0) - 10.7).abs() < 1e-9);
        assert!((beat.last_before(3.0) - 2.7).abs() < 1e-9);
        assert_eq!(felt(1.0, 1.0, 0.25), 1.0);
        assert!((felt(1.0, 1.125, 0.25) - 0.25).abs() < 1e-6);
        assert_eq!(felt(1.0, 1.3, 0.25), 0.0);
    }
}

#[cfg(test)]
mod real_music {
    /// `BEATS_RAW=a.f32 cargo test --lib real_beats -- --ignored --nocapture`
    /// with 48 kHz stereo f32 samples: prints the tempo found over time.
    #[test]
    #[ignore]
    fn real_beats() {
        let Ok(path) = std::env::var("BEATS_RAW") else {
            return;
        };
        let bytes = std::fs::read(path).unwrap_or_default();
        let samples: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let mut finder = super::BeatFinder::new(0);
        let mut bpm = Vec::new();
        for piece in samples.chunks(4096) {
            if let Some(beat) = finder.push(piece) {
                bpm.push(format!(
                    "{:.0}@{:.2}",
                    60.0 / beat.period_s,
                    beat.at_s % beat.period_s
                ));
            }
        }
        println!("BEATS {}", bpm.join(" "));
        let started = std::time::Instant::now();
        let mut rises = super::Rises::new(0);
        let mut all = Vec::new();
        rises.push(&samples, &mut all);
        let beats = super::track(&all);
        let mut gaps: Vec<f32> = beats.windows(2).map(|w| w[1] - w[0]).collect();
        gaps.sort_by(f32::total_cmp);
        let median = gaps.get(gaps.len() / 2).copied().unwrap_or(1.0);
        let steady = gaps
            .iter()
            .filter(|g| (*g / median - 1.0).abs() < 0.08)
            .count();
        println!(
            "TRACK {} beats, {:.0} BPM, {}% steady, {:.0} ms",
            beats.len(),
            60.0 / median,
            100 * steady / gaps.len().max(1),
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
}
