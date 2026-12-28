//! The visualiser: moving shapes made from the music, for songs without a
//! video, in the manner of the media players of the early 2000s. SPEC
//! section 5, "Visualiser".
//!
//! This part is pure: sound and song time in, numbers for the shaders out.
//! `shaders/visualiser_step.frag` draws with them on top of the last
//! picture, zoomed, turned and faded (`gpu/visualiser.rs`).
//!
//! It moves in steps of 1/60 s of song time, not per frame drawn: it looks
//! the same on any display, and stands still when the song does (rule 1).

use std::f32::consts::{PI, TAU};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::audio::beats;
use crate::media::audio::OUTPUT_RATE;
use crate::theme;

const STEPS_PER_S: f64 = 60.0;
/// A slow computer skips steps beyond this many for one frame.
const MOST_STEPS: i64 = 4;
/// Samples looked at (43 ms). A power of two, for the FFT.
pub const WINDOW: usize = 2048;

/// Points of the waveform, and samples for each.
const WAVE: usize = 256;
const SAMPLES_PER_POINT: usize = 4;
/// Bars, spread evenly over the octaves between these.
const BANDS: usize = 48;
const LOWEST_HZ: f32 = 45.0;
const HIGHEST_HZ: f32 = 14_000.0;
/// A bar is empty this far below the loudest sound of late.
const RANGE_DB: f32 = 54.0;
/// Music has less energy the higher it is: lift it, to fill the bars.
const TILT_DB_PER_OCTAVE: f32 = 3.5;

/// Per step: how much of the way bars rise, how far they fall, and how fast
/// the peaks' fall gathers speed.
const RISE: f32 = 0.55;
const FALL: f32 = 0.022;
const PEAK_GRAVITY: f32 = 0.0009;
/// How fast the loudness it adapts to is forgotten, per step, and the
/// quietest it adapts to (so silence stays still).
const FORGET: f32 = 0.998;
const QUIETEST: f32 = 0.03;
/// Seconds a beat's push lasts.
const BEAT_FADE_S: f64 = 0.35;

/// The scenes: smoke, tunnel, flower and bars, as numbered in the shaders.
const SCENES: usize = 4;
/// Seconds of song a scene stays, and of that how long the next fades in.
const SCENE_S: f64 = 26.0;
const SCENE_FADE_S: f64 = 4.0;

/// What the shaders get: rows of four, in the order of `Music` in
/// `shaders/visualiser.glsl`.
pub const ROWS: usize = 3 + 4 + (WAVE + 2 * BANDS) / 4;
pub type Uniforms = [[f32; 4]; ROWS];
/// Where in it the GPU puts the window's width over its height.
pub const ASPECT: (usize, usize) = (0, 1);

/// One moment of the visualiser, for the GPU.
pub struct Frame {
    /// Never the same twice. The same frame drawn again doesn't move.
    pub id: u64,
    /// The visualiser it belongs to: another one starts from black.
    pub run: u64,
    /// How many steps it is after the last.
    pub steps: u32,
    pub uniforms: Uniforms,
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub struct Visualiser {
    look: theme::Visualiser,
    run: u64,
    /// Which scene comes first.
    first_scene: usize,
    step: Option<i64>,
    /// Bars, 0 to 1; their peaks, and how fast those fall.
    bands: [f32; BANDS],
    peaks: [f32; BANDS],
    falling: [f32; BANDS],
    /// The loudest of late: of the wave, and of the spectrum.
    loudest_wave: f32,
    loudest_band: f32,
    last: Option<Arc<Frame>>,
}

impl Visualiser {
    /// `song` decides the first scene, so songs differ and one song always
    /// looks the same.
    pub fn new(look: theme::Visualiser, song: &str) -> Visualiser {
        let sum: usize = song.bytes().map(usize::from).sum();
        Visualiser {
            look,
            run: next_id(),
            first_scene: sum % SCENES,
            step: None,
            bands: [0.0; BANDS],
            peaks: [0.0; BANDS],
            falling: [0.0; BANDS],
            loudest_wave: 0.0,
            loudest_band: 0.0,
            last: None,
        }
    }

    /// The picture at song time `t`. `sound` fills the samples around `t`;
    /// it is only asked when there is a step to make. `beat`: the last beat
    /// before `t`.
    pub fn at(&mut self, t: f64, beat: Option<f64>, sound: impl FnOnce(&mut [f32])) -> Arc<Frame> {
        let step = (t * STEPS_PER_S).floor() as i64;
        let steps = match self.step {
            // After a jump back it goes on from the picture it has.
            Some(before) if step >= before => (step - before).min(MOST_STEPS),
            _ => 1,
        };
        if steps == 0
            && let Some(last) = &self.last
        {
            return Arc::clone(last);
        }
        self.step = Some(step);

        let mut samples = vec![0.0; WINDOW];
        sound(&mut samples);
        let heard = band_levels(&samples);
        for _ in 0..steps {
            self.follow(&heard);
        }
        let wave = self.wave(&samples, steps);
        let beat = beat.map_or(0.0, |b| beats::felt(b, t, BEAT_FADE_S));
        let frame = Arc::new(Frame {
            id: next_id(),
            run: self.run,
            steps: steps as u32,
            uniforms: self.uniforms(t, beat, &wave),
        });
        self.last = Some(Arc::clone(&frame));
        frame
    }

    /// One step of the bars towards `heard`, and of their peaks.
    fn follow(&mut self, heard: &[f32; BANDS]) {
        let loudest = heard.iter().copied().fold(QUIETEST, f32::max);
        self.loudest_band = loudest.max(self.loudest_band * FORGET);
        for (i, &level) in heard.iter().enumerate() {
            let db = 20.0 * (level / self.loudest_band).max(1e-6).log10();
            let wanted = (1.0 + db / RANGE_DB).clamp(0.0, 1.0);
            let bar = &mut self.bands[i];
            *bar = if wanted > *bar {
                *bar + (wanted - *bar) * RISE
            } else {
                (*bar - FALL).max(wanted)
            };
            self.falling[i] += PEAK_GRAVITY;
            self.peaks[i] -= self.falling[i];
            if self.peaks[i] <= *bar {
                self.peaks[i] = *bar;
                self.falling[i] = 0.0;
            }
        }
    }

    /// The waveform, -1 to 1, about as tall in quiet songs as in loud ones.
    fn wave(&mut self, samples: &[f32], steps: i64) -> [f32; WAVE] {
        let length = WAVE * SAMPLES_PER_POINT;
        // Start where the wave rises through zero, so it doesn't jitter.
        let start = (1..samples.len() - length)
            .find(|&i| samples[i - 1] < 0.0 && samples[i] >= 0.0)
            .unwrap_or(0);
        let shown = &samples[start..start + length];
        let loudest = shown.iter().fold(QUIETEST, |most, s| most.max(s.abs()));
        self.loudest_wave = loudest.max(self.loudest_wave * FORGET.powi(steps as i32));
        std::array::from_fn(|i| {
            let point = &shown[i * SAMPLES_PER_POINT..(i + 1) * SAMPLES_PER_POINT];
            point.iter().sum::<f32>() / SAMPLES_PER_POINT as f32 / self.loudest_wave
        })
    }

    fn uniforms(&self, t: f64, beat: f32, wave: &[f32; WAVE]) -> Uniforms {
        let (scene, next, fade) = scene_at(t, self.first_scene);
        let third = BANDS / 3;
        let mean = |bands: &[f32]| bands.iter().sum::<f32>() / bands.len() as f32;
        let mut out = [[0.0; 4]; ROWS];
        // The aspect is filled in by the GPU side.
        out[0] = [t.max(0.0) as f32, 1.0, beat, self.look.brightness];
        out[1] = [scene as f32, next as f32, fade, 0.0];
        out[2] = [
            mean(&self.bands[..third]),
            mean(&self.bands[third..2 * third]),
            mean(&self.bands[2 * third..]),
            0.0,
        ];
        let [a, b, c] = self.look.colors;
        for (row, color) in out[3..7].iter_mut().zip([a, b, c, self.look.ground]) {
            *row = [color.r, color.g, color.b, color.a];
        }
        let numbers = wave.iter().chain(&self.bands).chain(&self.peaks);
        for (slot, number) in out[7..].as_flattened_mut().iter_mut().zip(numbers) {
            *slot = *number;
        }
        out
    }
}

/// The scene at song time `t`, the one after it, and how far that one has
/// faded in.
fn scene_at(t: f64, first: usize) -> (usize, usize, f32) {
    let t = t.max(0.0);
    let turn = (t / SCENE_S).floor();
    let left = (turn + 1.0) * SCENE_S - t;
    let scene = (first + turn as usize) % SCENES;
    let fade = (1.0 - left / SCENE_FADE_S).clamp(0.0, 1.0);
    (scene, (scene + 1) % SCENES, fade as f32)
}

/// How loud each band is: 1 for a pure tone at full volume, before the
/// lift for high notes.
fn band_levels(samples: &[f32]) -> [f32; BANDS] {
    let mut re: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(i, s)| s * (0.5 - 0.5 * (TAU * i as f32 / WINDOW as f32).cos()))
        .collect();
    re.resize(WINDOW, 0.0);
    let mut im = vec![0.0; WINDOW];
    fft(&mut re, &mut im);
    // The window lets half of a tone through, and half of that is in the
    // mirrored upper part.
    let scale = 4.0 / WINDOW as f32;
    let size = |bin: usize| re[bin].hypot(im[bin]) * scale;

    let bin_hz = OUTPUT_RATE as f32 / WINDOW as f32;
    let octaves = (HIGHEST_HZ / LOWEST_HZ).log2();
    let edge = |i: usize| LOWEST_HZ * (octaves * i as f32 / BANDS as f32).exp2() / bin_hz;
    std::array::from_fn(|i| {
        let (from, to) = (edge(i), edge(i + 1));
        let (first, last) = (from.ceil() as usize, to.floor() as usize);
        let level = if first <= last {
            (first..=last).map(size).fold(0.0, f32::max)
        } else {
            // Low bands are narrower than a bin: go between its neighbours.
            let middle = (from + to) / 2.0;
            let below = middle.floor() as usize;
            let part = middle.fract();
            size(below) * (1.0 - part) + size(below + 1) * part
        };
        let lift_db = TILT_DB_PER_OCTAVE * octaves * i as f32 / BANDS as f32;
        level * 10.0f32.powf(lift_db / 20.0)
    })
}

/// A fast Fourier transform in place (radix 2). Both slices have the same
/// length, a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    // Put the inputs in bit-reversed order.
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        for k in 0..half {
            let (sin, cos) = (-PI * k as f32 / half as f32).sin_cos();
            for a in (k..n).step_by(2 * half) {
                let b = a + half;
                let (x, y) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    fn tone(hz: f32, volume: f32) -> impl Fn(&mut [f32]) {
        move |out: &mut [f32]| {
            for (i, s) in out.iter_mut().enumerate() {
                *s = volume * (TAU * hz * i as f32 / OUTPUT_RATE as f32).sin();
            }
        }
    }

    fn visualiser() -> Visualiser {
        Visualiser::new(Theme::clean().visualiser, "Song")
    }

    fn loudest_band(hz: f32) -> usize {
        let mut samples = vec![0.0; WINDOW];
        tone(hz, 1.0)(&mut samples);
        let levels = band_levels(&samples);
        (0..BANDS)
            .max_by(|&a, &b| levels[a].total_cmp(&levels[b]))
            .expect("bands")
    }

    #[test]
    fn a_tone_lands_in_its_band() {
        let octaves = (HIGHEST_HZ / LOWEST_HZ).log2();
        for hz in [110.0f32, 440.0, 1000.0, 5000.0] {
            let expected = (hz / LOWEST_HZ).log2() / octaves * BANDS as f32;
            let found = loudest_band(hz) as f32 + 0.5;
            assert!((found - expected).abs() <= 1.5, "{hz} Hz: {found}");
        }
    }

    #[test]
    fn a_full_tone_measures_one() {
        let bin = 40;
        let hz = bin as f32 * OUTPUT_RATE as f32 / WINDOW as f32;
        let mut re = vec![0.0; WINDOW];
        tone(hz, 1.0)(&mut re);
        let mut im = vec![0.0; WINDOW];
        fft(&mut re, &mut im);
        let size = re[bin].hypot(im[bin]) * 2.0 / WINDOW as f32;
        assert!((size - 1.0).abs() < 0.01, "{size}");
        assert!(re[bin + 5].hypot(im[bin + 5]) * 2.0 / WINDOW as f32 <= 0.01);
    }

    #[test]
    fn quiet_songs_look_like_loud_ones() {
        let (mut loud, mut quiet) = (visualiser(), visualiser());
        for i in 0..60 {
            let t = f64::from(i) / 30.0;
            loud.at(t, None, tone(440.0, 0.9));
            quiet.at(t, None, tone(440.0, 0.1));
        }
        for (a, b) in loud.bands.iter().zip(&quiet.bands) {
            assert!((a - b).abs() < 0.02, "{a} {b}");
        }
    }

    #[test]
    fn silence_is_empty_and_flat() {
        let mut v = visualiser();
        let frame = v.at(1.0, None, |out| out.fill(0.0));
        assert!(v.bands.iter().chain(&v.peaks).all(|&b| b == 0.0));
        assert!(frame.uniforms.as_flattened().iter().all(|n| n.is_finite()));
        assert!(frame.uniforms[7..].as_flattened().iter().all(|&n| n == 0.0));
    }

    #[test]
    fn it_moves_with_song_time_only() {
        let mut v = visualiser();
        let first = v.at(1.0, None, tone(440.0, 0.5));
        // Paused, or a display faster than 60 Hz: the same picture.
        let again = v.at(1.0, None, |_| panic!("no need to listen"));
        assert_eq!(first.id, again.id);
        assert_eq!(v.at(1.0 + 2.1 / 60.0, None, tone(440.0, 0.5)).steps, 2);
        assert_eq!(v.at(9.0, None, tone(440.0, 0.5)).steps, 4);
        // A jump back moves on too.
        let back = v.at(2.0, None, tone(440.0, 0.5));
        assert_eq!((back.steps, back.run), (1, first.run));
    }

    #[test]
    fn peaks_stay_above_falling_bars() {
        let mut v = visualiser();
        for i in 0..30 {
            v.at(f64::from(i) / 60.0, None, tone(440.0, 0.5));
        }
        for i in 30..45 {
            v.at(f64::from(i) / 60.0, None, |out| out.fill(0.0));
        }
        let top = loudest_band(440.0);
        assert!(v.peaks[top] > v.bands[top] + 0.05);
        assert!(v.bands.iter().zip(&v.peaks).all(|(b, p)| p >= b));
    }

    #[test]
    fn scenes_take_turns_and_fade() {
        assert_eq!(scene_at(-3.0, 1), (1, 2, 0.0));
        assert_eq!(scene_at(10.0, 3), (3, 0, 0.0));
        let (scene, next, fade) = scene_at(SCENE_S - SCENE_FADE_S / 2.0, 0);
        assert_eq!((scene, next), (0, 1));
        assert!((fade - 0.5).abs() < 1e-6);
        // The one that faded in is the next turn's own.
        assert_eq!(scene_at(SCENE_S, 0).0, 1);
    }
}
