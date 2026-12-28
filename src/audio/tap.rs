//! The last seconds of decoded music, for the visualiser to look at.
//!
//! The decoder thread writes here and the main thread reads. The audio
//! callback has nothing to do with it, so a lock is fine (rule 3).
//! Samples are kept by song frame: the reader asks for the sound at the
//! song's position, so the picture follows the audio clock (rule 1).

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::media::audio::{OUTPUT_CHANNELS, OUTPUT_RATE};

/// Decoding runs up to half a second ahead of what is heard, and one packet
/// more: this leaves plenty behind that.
const KEPT: usize = 2 * OUTPUT_RATE as usize;

pub struct Tap {
    ring: Mutex<Ring>,
}

struct Ring {
    /// Mono; song frame `n` is at `n % KEPT`.
    samples: Vec<f32>,
    /// The song frames held: from `first` up to, not including, `end`.
    first: u64,
    end: u64,
}

impl Tap {
    pub fn new() -> Tap {
        Tap {
            ring: Mutex::new(Ring {
                samples: vec![0.0; KEPT],
                first: 0,
                end: 0,
            }),
        }
    }

    /// The ring is only samples: usable even if a thread died holding it.
    fn lock(&self) -> MutexGuard<'_, Ring> {
        self.ring.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds interleaved stereo samples starting at song frame `at`. A jump
    /// (a seek) drops what was there.
    pub fn push(&self, at: u64, samples: &[f32]) {
        let mut ring = self.lock();
        if at != ring.end {
            ring.first = at;
            ring.end = at;
        }
        for frame in samples.as_chunks::<OUTPUT_CHANNELS>().0 {
            let slot = (ring.end % KEPT as u64) as usize;
            ring.samples[slot] = frame.iter().sum::<f32>() / OUTPUT_CHANNELS as f32;
            ring.end += 1;
        }
        ring.first = ring.first.max(ring.end.saturating_sub(KEPT as u64));
    }

    /// Fills `out` with the sound around song time `t`, its middle at `t`.
    /// What isn't there (before the start, after a seek) is silence.
    pub fn around(&self, t: f64, out: &mut [f32]) {
        let start = (t * f64::from(OUTPUT_RATE)).round() as i64 - out.len() as i64 / 2;
        let ring = self.lock();
        for (i, sample) in out.iter_mut().enumerate() {
            *sample = match u64::try_from(start + i as i64) {
                Ok(frame) if (ring.first..ring.end).contains(&frame) => {
                    ring.samples[(frame % KEPT as u64) as usize]
                }
                _ => 0.0,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stereo frames whose value says which song frame they are.
    fn numbered(from: u64, frames: u64) -> Vec<f32> {
        (from..from + frames)
            .flat_map(|n| [n as f32; OUTPUT_CHANNELS])
            .collect()
    }

    fn seconds(frame: u64) -> f64 {
        frame as f64 / f64::from(OUTPUT_RATE)
    }

    #[test]
    fn gives_the_sound_around_a_time() {
        let tap = Tap::new();
        tap.push(0, &numbered(0, 1000));
        tap.push(1000, &numbered(1000, 1000));
        let mut out = [0.0; 4];
        tap.around(seconds(1000), &mut out);
        assert_eq!(out, [998.0, 999.0, 1000.0, 1001.0]);
    }

    #[test]
    fn silence_outside_what_is_there() {
        let tap = Tap::new();
        tap.push(0, &numbered(5, 2));
        let mut out = [9.0; 4];
        tap.around(0.0, &mut out);
        assert_eq!(out, [0.0, 0.0, 5.0, 6.0]);
        // During the lead-in the time is before the song.
        tap.around(-3.0, &mut out);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn a_seek_drops_the_old_sound() {
        let tap = Tap::new();
        tap.push(0, &numbered(0, 100));
        tap.push(5000, &numbered(5000, 100));
        let mut out = [9.0; 2];
        tap.around(seconds(50), &mut out);
        assert_eq!(out, [0.0; 2]);
        tap.around(seconds(5050), &mut out);
        assert_eq!(out, [5049.0, 5050.0]);
    }

    #[test]
    fn keeps_only_the_last_seconds() {
        let tap = Tap::new();
        let long = KEPT as u64 + 500;
        tap.push(0, &numbered(0, long));
        let mut out = [9.0; 2];
        tap.around(seconds(100), &mut out);
        assert_eq!(out, [0.0; 2]);
        tap.around(seconds(long - 1), &mut out);
        assert_eq!(out, [(long - 2) as f32, (long - 1) as f32]);
    }
}
