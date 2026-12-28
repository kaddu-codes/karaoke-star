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

use crate::media::audio::OUTPUT_RATE;
use crate::palette::Palette;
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
const RANGE_DB: f32 = 42.0;
/// Music has less energy the higher it is: lift it, to fill the bars.
const TILT_DB_PER_OCTAVE: f32 = 3.5;

/// Per step: how much of the way bars rise, how far they fall, and how fast
/// the peaks' fall gathers speed.
const RISE: f32 = 0.7;
const FALL: f32 = 0.035;
const PEAK_GRAVITY: f32 = 0.0009;
/// How fast the loudness it adapts to is forgotten, per step, and the
/// quietest it adapts to (so silence stays still).
const FORGET: f32 = 0.998;
const QUIETEST: f32 = 0.03;
/// The song's own loudest is forgotten much more slowly: a quiet verse
/// should look quiet beside the chorus.
const FORGET_LOUDEST: f32 = 0.9997;

/// The bands a kick drum, a snare and a hi-hat are heard in: up to about
/// 140 Hz, 200 Hz to 2.5 kHz, and from 5 kHz.
const KICK: std::ops::Range<usize> = 0..10;
const SNARE: std::ops::Range<usize> = 13..34;
const HAT: std::ops::Range<usize> = 40..BANDS;

/// The scenes, as numbered in `shaders/visualiser.glsl`.
const SCENES: usize = 8;
const SMOKE: usize = 0;
const BARS: usize = 2;
const AURORA: usize = 3;
/// Seconds of song a scene stays, and of that how long the next fades in.
const SCENE_S: f64 = 26.0;
const SCENE_FADE_S: f64 = 4.0;

/// What the shaders get: rows of four, in the order of `Music` in
/// `shaders/visualiser.glsl`.
pub const ROWS: usize = HEAD + BURSTS + SPARKS + (WAVE + 2 * BANDS) / 4;
/// The moment, the scenes, the parts, the hits, and the theme's colours:
/// three for light and the ground.
const HEAD: usize = 4 + 4;
/// Fireworks and sparks in the air at once.
const BURSTS: usize = 4;
const SPARKS: usize = 24;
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

/// One drum, heard as a jump in its part of the sound: how far it is above
/// its own average, against the biggest jumps of late. So it answers to
/// soft drums as to hard ones, and not to a held note.
#[derive(Default)]
struct Drum {
    average: f32,
    biggest: f32,
    /// 1 as a hit lands, then fading.
    pulse: f32,
}

impl Drum {
    /// One step. True as a hit lands.
    fn follow(&mut self, level: f32) -> bool {
        let jump = (level - self.average).max(0.0);
        self.average += (level - self.average) * 0.05;
        self.biggest = jump.max(self.biggest * 0.99);
        // Small wobbles are no hits.
        let least = (0.3 * self.average).max(0.01);
        let hit = jump / self.biggest.max(least);
        let before = self.pulse;
        self.pulse = hit.max(self.pulse * 0.88);
        before < 0.45 && self.pulse >= 0.55
    }
}

/// Something thrown off by a hit. Places are in half window heights from
/// the middle, y down.
#[derive(Clone, Copy, Default)]
struct Spark {
    at: [f32; 2],
    speed: [f32; 2],
    /// Its light, 1 falling to 0.
    left: f32,
    color: f32,
}

#[derive(Clone, Copy)]
struct Burst {
    at: [f32; 2],
    /// 0 to 1; 1 is over.
    age: f32,
    dice: f32,
}

pub struct Visualiser {
    look: theme::Visualiser,
    run: u64,
    /// Which scene comes first.
    first_scene: usize,
    /// How many sparks fly, 0 to 1.
    share: f32,
    kick: Drum,
    snare: Drum,
    hat: Drum,
    /// How loud the song is now beside its loudest, 0 to 1.
    energy: f32,
    loudest: f32,
    /// What moves the shapes in place of time: faster in loud parts.
    travelled: f32,
    sparks: [Spark; SPARKS],
    next_spark: usize,
    bursts: [Burst; BURSTS],
    next_burst: usize,
    dice: u32,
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
            share: 1.0,
            kick: Drum::default(),
            snare: Drum::default(),
            hat: Drum::default(),
            energy: 0.0,
            loudest: 0.0,
            travelled: 0.0,
            sparks: [Spark::default(); SPARKS],
            next_spark: 0,
            bursts: [Burst {
                at: [0.0; 2],
                age: 1.0,
                dice: 0.0,
            }; BURSTS],
            next_burst: 0,
            dice: sum as u32 | 1,
            step: None,
            bands: [0.0; BANDS],
            peaks: [0.0; BANDS],
            falling: [0.0; BANDS],
            loudest_wave: 0.0,
            loudest_band: 0.0,
            last: None,
        }
    }

    /// How many sparks the hits throw off: 0 for none, 1 for all.
    pub fn set_sparks(&mut self, share: f32) {
        self.share = share.clamp(0.0, 1.0);
    }

    /// Colours of the song's own, in place of the theme's.
    pub fn set_colors(&mut self, palette: Palette) {
        self.look.colors = palette.colors;
        self.look.ground = palette.ground;
    }

    /// The picture at song time `t`. `sound` fills the samples around `t`;
    /// it is only asked when there is a step to make.
    pub fn at(&mut self, t: f64, sound: impl FnOnce(&mut [f32])) -> Arc<Frame> {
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
        let power = samples.iter().map(|s| s * s).sum::<f32>() / WINDOW as f32;
        for _ in 0..steps {
            self.follow(&heard);
            self.feel(&heard, power.sqrt(), scene_at(t, self.first_scene).0);
        }
        let wave = self.wave(&samples, steps);
        let frame = Arc::new(Frame {
            id: next_id(),
            run: self.run,
            steps: steps as u32,
            uniforms: self.uniforms(t, &wave),
        });
        self.last = Some(Arc::clone(&frame));
        frame
    }

    /// One step of the hits and the energy, and of what they set off.
    fn feel(&mut self, heard: &[f32; BANDS], loudness: f32, scene: usize) {
        let mean = |bands: &[f32]| bands.iter().sum::<f32>() / bands.len() as f32;
        let kicked = self.kick.follow(mean(&heard[KICK]));
        let snared = self.snare.follow(mean(&heard[SNARE]));
        self.hat.follow(mean(&heard[HAT]));

        self.loudest = loudness.max(self.loudest * FORGET_LOUDEST).max(QUIETEST);
        self.energy += (loudness / self.loudest - self.energy) * 0.12;
        self.travelled += (0.3 + 1.3 * self.energy + 2.2 * self.kick.pulse) / STEPS_PER_S as f32;

        for spark in &mut self.sparks {
            for (at, speed) in spark.at.iter_mut().zip(&mut spark.speed) {
                *at += *speed;
                *speed *= 0.975;
            }
            // Gone after three quarters of a second.
            spark.left = (spark.left - 1.0 / 45.0).max(0.0);
        }
        for burst in &mut self.bursts {
            // Gone after a second and a half.
            burst.age = (burst.age + 1.0 / 90.0).min(1.0);
        }
        let wanted = if kicked {
            10.0
        } else if snared {
            5.0
        } else {
            0.0
        };
        for _ in 0..(wanted * self.share).round() as usize {
            self.throw_spark(scene);
        }
        if kicked {
            let at = [self.roll() * 2.6 - 1.3, self.roll() * 0.9 - 0.7];
            self.bursts[self.next_burst] = Burst {
                at,
                age: 0.0,
                dice: self.roll(),
            };
            self.next_burst = (self.next_burst + 1) % BURSTS;
        }
    }

    /// Throws a spark off the shape of this scene.
    fn throw_spark(&mut self, scene: usize) {
        let (a, b, color) = (self.roll(), self.roll(), self.roll());
        let speed = 0.012 + 0.022 * b;
        let (at, speed) = match scene {
            // Up from the top of a bar (`bar_at` in the shaders, on a
            // window of 16:9).
            BARS => {
                let bar = (a * BANDS as f32) as usize % BANDS;
                let x = 0.06 + 0.88 * (bar as f32 + 0.4) / BANDS as f32;
                let y = 0.80 - 0.58 * self.bands[bar];
                (
                    [(x * 2.0 - 1.0) * 16.0 / 9.0, y * 2.0 - 1.0],
                    [(color - 0.5) * 0.010, -speed],
                )
            }
            // Up and down from along the middle.
            SMOKE | AURORA => {
                let way = if color < 0.5 { -1.0 } else { 1.0 };
                ([a * 3.2 - 1.6, 0.0], [(b - 0.5) * 0.012, way * speed])
            }
            // Outwards from the middle.
            _ => {
                let (sin, cos) = (a * TAU).sin_cos();
                ([0.25 * cos, 0.25 * sin], [speed * cos, speed * sin])
            }
        };
        self.sparks[self.next_spark] = Spark {
            at,
            speed,
            left: 1.0,
            color,
        };
        self.next_spark = (self.next_spark + 1) % SPARKS;
    }

    /// A number from 0 to 1 that looks random (xorshift), the same each
    /// time a song is sung.
    fn roll(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        (self.dice >> 8) as f32 / (1u32 << 24) as f32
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

    fn uniforms(&self, t: f64, wave: &[f32; WAVE]) -> Uniforms {
        let (scene, next, fade) = scene_at(t, self.first_scene);
        let third = BANDS / 3;
        let mean = |bands: &[f32]| bands.iter().sum::<f32>() / bands.len() as f32;
        let mut out = [[0.0; 4]; ROWS];
        // The aspect is filled in by the GPU side.
        out[0] = [self.travelled, 1.0, self.energy, self.look.brightness];
        out[1] = [scene as f32, next as f32, fade, 0.0];
        out[2] = [
            mean(&self.bands[..third]),
            mean(&self.bands[third..2 * third]),
            mean(&self.bands[2 * third..]),
            0.0,
        ];
        out[3] = [self.kick.pulse, self.snare.pulse, self.hat.pulse, 0.0];
        let [a, b, c] = self.look.colors;
        for (row, color) in out[4..HEAD].iter_mut().zip([a, b, c, self.look.ground]) {
            *row = [color.r, color.g, color.b, color.a];
        }
        let (bursts, rest) = out[HEAD..].split_at_mut(BURSTS);
        for (row, burst) in bursts.iter_mut().zip(&self.bursts) {
            *row = [burst.at[0], burst.at[1], burst.age, burst.dice];
        }
        let (sparks, rest) = rest.split_at_mut(SPARKS);
        for (row, spark) in sparks.iter_mut().zip(&self.sparks) {
            *row = [spark.at[0], spark.at[1], spark.left, spark.color];
        }
        let numbers = wave.iter().chain(&self.bands).chain(&self.peaks);
        for (slot, number) in rest.as_flattened_mut().iter_mut().zip(numbers) {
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
            loud.at(t, tone(440.0, 0.9));
            quiet.at(t, tone(440.0, 0.1));
        }
        for (a, b) in loud.bands.iter().zip(&quiet.bands) {
            assert!((a - b).abs() < 0.02, "{a} {b}");
        }
    }

    #[test]
    fn silence_is_empty_and_flat() {
        let mut v = visualiser();
        let frame = v.at(1.0, |out| out.fill(0.0));
        assert!(v.bands.iter().chain(&v.peaks).all(|&b| b == 0.0));
        assert!(frame.uniforms.as_flattened().iter().all(|n| n.is_finite()));
        assert!(
            frame.uniforms[HEAD + BURSTS + SPARKS..]
                .as_flattened()
                .iter()
                .all(|&n| n == 0.0)
        );
    }

    #[test]
    fn it_moves_with_song_time_only() {
        let mut v = visualiser();
        let first = v.at(1.0, tone(440.0, 0.5));
        // Paused, or a display faster than 60 Hz: the same picture.
        let again = v.at(1.0, |_| panic!("no need to listen"));
        assert_eq!(first.id, again.id);
        assert_eq!(v.at(1.0 + 2.1 / 60.0, tone(440.0, 0.5)).steps, 2);
        assert_eq!(v.at(9.0, tone(440.0, 0.5)).steps, 4);
        // A jump back moves on too.
        let back = v.at(2.0, tone(440.0, 0.5));
        assert_eq!((back.steps, back.run), (1, first.run));
    }

    /// A held chord with a 60 Hz thump every half second.
    fn drums(t: f64, thump: f32) -> impl Fn(&mut [f32]) {
        move |out: &mut [f32]| {
            for (i, s) in out.iter_mut().enumerate() {
                let at = t as f32 + (i as f32 - WINDOW as f32 / 2.0) / OUTPUT_RATE as f32;
                let since = at.rem_euclid(0.5);
                *s = 0.1 * (TAU * 330.0 * at).sin() + 0.1 * (TAU * 82.0 * at).sin();
                *s += thump * (TAU * 60.0 * since).sin() * (-since * 14.0).exp();
            }
        }
    }

    #[test]
    fn each_kick_is_felt_once_soft_or_hard() {
        for thump in [0.15, 0.6] {
            let mut v = visualiser();
            let (mut on, mut between, mut launched) = (0.0f32, 1.0f32, 0);
            for i in 0..600 {
                let t = f64::from(i) / 60.0;
                let frame = v.at(t, drums(t, thump));
                if t < 2.0 {
                    continue;
                }
                let kick = frame.uniforms[3][0];
                on = on.max(kick);
                between = between.min(kick);
                let bursts = &frame.uniforms[HEAD..HEAD + BURSTS];
                launched += bursts.iter().filter(|b| b[2] == 0.0).count();
            }
            assert!(on > 0.9 && between < 0.15, "{thump}: {on} {between}");
            assert!((15..=17).contains(&launched), "{thump}: {launched}");
        }
    }

    #[test]
    fn a_held_note_is_no_hit() {
        let mut v = visualiser();
        for i in 0..300 {
            v.at(f64::from(i) / 60.0, drums(f64::from(i) / 60.0, 0.0));
        }
        assert!(v.kick.pulse < 0.3, "{}", v.kick.pulse);
    }

    #[test]
    fn quiet_parts_are_calmer_than_loud_ones() {
        let mut v = visualiser();
        let mut run = |from: u32, volume: f32| {
            let start = v.travelled;
            for i in from..from + 180 {
                v.at(f64::from(i) / 60.0, tone(440.0, volume));
            }
            (v.energy, v.travelled - start)
        };
        let (loud, far) = run(0, 0.8);
        let (quiet, near) = run(180, 0.16);
        assert!(loud > 0.95 && quiet < 0.25, "{loud} {quiet}");
        assert!(near < 0.6 * far, "{near} {far}");
    }

    #[test]
    fn no_sparks_when_they_are_off() {
        for (share, some) in [(1.0, true), (0.0, false)] {
            let mut v = visualiser();
            v.set_sparks(share);
            let mut seen = false;
            for i in 0..120 {
                let t = f64::from(i) / 60.0;
                v.at(t, drums(t, 0.6));
                seen |= v.sparks.iter().any(|s| s.left > 0.0);
            }
            assert_eq!(seen, some);
        }
    }

    #[test]
    fn peaks_stay_above_falling_bars() {
        let mut v = visualiser();
        for i in 0..30 {
            v.at(f64::from(i) / 60.0, tone(440.0, 0.5));
        }
        for i in 30..45 {
            v.at(f64::from(i) / 60.0, |out| out.fill(0.0));
        }
        let top = loudest_band(440.0);
        assert!(v.peaks[top] > v.bands[top] + 0.05);
        assert!(v.bands.iter().zip(&v.peaks).all(|(b, p)| p >= b));
    }

    #[test]
    fn scenes_take_turns_and_fade() {
        assert_eq!(scene_at(-3.0, 1), (1, 2, 0.0));
        assert_eq!(scene_at(10.0, SCENES - 1), (SCENES - 1, 0, 0.0));
        let (scene, next, fade) = scene_at(SCENE_S - SCENE_FADE_S / 2.0, 0);
        assert_eq!((scene, next), (0, 1));
        assert!((fade - 0.5).abs() < 1e-6);
        // The one that faded in is the next turn's own.
        assert_eq!(scene_at(SCENE_S, 0).0, 1);
    }
}
