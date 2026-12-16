//! How loud a song is, so every song can play equally loud (the "Same
//! loudness" setting, SPEC section 5). Integrated loudness after ITU-R
//! BS.1770 / EBU R128, in LUFS: the sound is weighted the way ears hear it
//! (K-weighting), measured in 400 ms blocks every 100 ms, and blocks of
//! near silence and quiet passages are left out (gating). Pure: no SDL or
//! FFmpeg.

/// Songs are brought to this loudness: what streaming services use.
pub const TARGET_LUFS: f32 = -14.0;
/// Quiet songs are made at most this much louder (dB)...
const MOST_BOOST_DB: f32 = 12.0;
/// ...and never so much that their loudest sample would clip.
const PEAK_LIMIT: f32 = 1.0;

/// The meter takes 48 kHz stereo.
const RATE: usize = 48_000;
const STEP: usize = RATE / 10;
/// A block is 4 steps (400 ms), one starting every step (75% overlap).
const STEPS_PER_BLOCK: usize = 4;
const ABSOLUTE_GATE_LUFS: f64 = -70.0;
const RELATIVE_GATE_LU: f64 = 10.0;

/// A song's measurements.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    /// Integrated loudness, LUFS.
    pub lufs: f32,
    /// The loudest sample, 1 is full scale.
    pub peak: f32,
}

/// How much to scale a song measured as `loudness` to reach the target:
/// 1 for one not measured, or silent.
pub fn gain(loudness: Option<Loudness>) -> f32 {
    let Some(l) = loudness else { return 1.0 };
    if !l.lufs.is_finite() {
        return 1.0;
    }
    let db = (TARGET_LUFS - l.lufs).min(MOST_BOOST_DB);
    let wanted = 10f32.powf(db / 20.0);
    // Louder only as far as the peaks allow; quieter always.
    let room = if l.peak > 0.0 {
        PEAK_LIMIT / l.peak
    } else {
        1.0
    };
    if wanted > 1.0 {
        wanted.min(room.max(1.0))
    } else {
        wanted
    }
}

/// One stage of the K-weighting filter, for one channel.
#[derive(Debug, Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    /// The last two inputs and outputs.
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 2]) -> Biquad {
        Biquad {
            b,
            a,
            ..Biquad::default()
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// The K-weighting filter at 48 kHz (BS.1770's coefficients): a shelf
/// that lifts the highs, as the head does, then a high-pass.
fn k_weighting() -> [Biquad; 2] {
    [
        Biquad::new(
            [
                1.535_124_859_586_97,
                -2.691_696_189_406_38,
                1.198_392_810_852_85,
            ],
            [-1.690_659_293_182_41, 0.732_480_774_215_85],
        ),
        Biquad::new(
            [1.0, -2.0, 1.0],
            [-1.990_047_454_833_98, 0.990_072_250_366_21],
        ),
    ]
}

/// Measures a song as it is decoded: feed it the samples with `push`, then
/// ask `finish`.
pub struct Meter {
    filters: [[Biquad; 2]; 2],
    /// The weighted energy of the step being filled, and its samples.
    energy: f64,
    filled: usize,
    /// Each finished step's mean energy, both channels added.
    steps: Vec<f64>,
    peak: f32,
}

impl Default for Meter {
    fn default() -> Meter {
        Meter::new()
    }
}

impl Meter {
    pub fn new() -> Meter {
        Meter {
            filters: [k_weighting(), k_weighting()],
            energy: 0.0,
            filled: 0,
            steps: Vec::new(),
            peak: 0.0,
        }
    }

    /// Interleaved stereo at 48 kHz, any amount.
    pub fn push(&mut self, samples: &[f32]) {
        for frame in samples.as_chunks::<2>().0 {
            for (channel, &sample) in frame.iter().enumerate() {
                self.peak = self.peak.max(sample.abs());
                let [shelf, high_pass] = &mut self.filters[channel];
                let weighted = high_pass.run(shelf.run(f64::from(sample)));
                self.energy += weighted * weighted;
            }
            self.filled += 1;
            if self.filled == STEP {
                self.steps.push(self.energy / STEP as f64);
                self.energy = 0.0;
                self.filled = 0;
            }
        }
    }

    /// The song's loudness; `None` if it was too short or silent.
    pub fn finish(&self) -> Option<Loudness> {
        let blocks: Vec<f64> = self
            .steps
            .windows(STEPS_PER_BLOCK)
            .map(|w| w.iter().sum::<f64>() / STEPS_PER_BLOCK as f64)
            .collect();
        let above = |gate: f64| -> Vec<f64> {
            blocks.iter().copied().filter(|&e| lufs(e) > gate).collect()
        };
        let loud = above(ABSOLUTE_GATE_LUFS);
        if loud.is_empty() {
            return None;
        }
        let relative = lufs(mean(&loud)) - RELATIVE_GATE_LU;
        let kept = above(relative.max(ABSOLUTE_GATE_LUFS));
        Some(Loudness {
            lufs: lufs(mean(&kept)) as f32,
            peak: self.peak,
        })
    }
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len().max(1) as f64
}

/// Loudness of a mean weighted energy (BS.1770's formula).
fn lufs(energy: f64) -> f64 {
    -0.691 + 10.0 * energy.max(1e-20).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `seconds` of a stereo sine at `hz`, peak `amplitude`.
    fn sine(hz: f64, amplitude: f32, seconds: f64) -> Vec<f32> {
        let frames = (seconds * RATE as f64) as usize;
        (0..frames)
            .flat_map(|i| {
                let t = i as f64 / RATE as f64;
                let s = amplitude * (2.0 * std::f64::consts::PI * hz * t).sin() as f32;
                [s, s]
            })
            .collect()
    }

    fn measure(samples: &[f32]) -> Option<Loudness> {
        let mut meter = Meter::new();
        // In pieces, as the decoder gives them.
        for piece in samples.chunks(1234 * 2) {
            meter.push(piece);
        }
        meter.finish()
    }

    #[test]
    fn a_full_scale_tone_in_both_channels_is_about_0_lufs() {
        // BS.1770: a 0 dBFS 1 kHz sine in one channel reads -3.01 LUFS,
        // so in two it reads 0.
        let l = measure(&sine(1000.0, 1.0, 5.0)).unwrap();
        assert!(l.lufs.abs() < 0.1, "{}", l.lufs);
        assert!((l.peak - 1.0).abs() < 1e-3);
    }

    #[test]
    fn half_as_loud_is_6_db_less() {
        let l = measure(&sine(1000.0, 0.5, 5.0)).unwrap();
        assert!((l.lufs + 6.02).abs() < 0.1, "{}", l.lufs);
    }

    #[test]
    fn silence_and_quiet_stretches_are_left_out() {
        assert_eq!(measure(&vec![0.0; RATE * 2 * 5]), None);
        // A song with a long silent intro reads like the song alone.
        let mut song = vec![0.0; RATE * 2 * 10];
        song.extend(sine(1000.0, 0.5, 5.0));
        let l = measure(&song).unwrap();
        assert!((l.lufs + 6.02).abs() < 0.2, "{}", l.lufs);
    }

    #[test]
    fn loud_songs_are_turned_down_and_quiet_ones_up_without_clipping() {
        // -8 LUFS: 6 dB down.
        let g = gain(Some(Loudness {
            lufs: -8.0,
            peak: 1.0,
        }));
        assert!((g - 0.501).abs() < 0.01);
        // -20 LUFS with room: 6 dB up.
        let g = gain(Some(Loudness {
            lufs: -20.0,
            peak: 0.25,
        }));
        assert!((g - 1.995).abs() < 0.01);
        // -20 LUFS peaking at 0.8: only up to full scale.
        let g = gain(Some(Loudness {
            lufs: -20.0,
            peak: 0.8,
        }));
        assert!((g - 1.25).abs() < 1e-4);
        // Very quiet: at most 12 dB.
        let g = gain(Some(Loudness {
            lufs: -40.0,
            peak: 0.01,
        }));
        assert!((g - 3.981).abs() < 0.01);
        // Not measured: as it is.
        assert_eq!(gain(None), 1.0);
    }
}
