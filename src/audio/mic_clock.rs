//! When a microphone sample was recorded. SPEC section 6: each mic runs on
//! its own clock; timestamp incoming blocks and correct drift.
//!
//! The recording callback notes, for each block, how many samples have
//! arrived in total and when (on the monotonic timer). If the mic ran at
//! exactly 48 kHz with no delays, `time - samples / 48000` would be the same
//! number every time: the moment sample 0 was recorded. In practice each
//! block arrives a little late, by varying amounts, and the mic's crystal
//! runs a little fast or slow. So we track that number like this:
//!
//! - A block can arrive late but never early. A lower value is better
//!   evidence, and is taken at once.
//! - A higher value may be lateness or a slow mic. We move towards it
//!   slowly, which follows a slow mic without the jitter.
//!
//! Pure: no SDL, no threads. Times are seconds on the monotonic timer.

/// Share of the gap closed per block when the new value is higher. At 100
/// blocks a second this follows a drift within seconds while ignoring
/// one-off delays.
const RISE: f64 = 0.01;
/// A block this much later than expected means the recording stopped and
/// restarted (a USB hiccup, the system waking up): start again.
const RESTART_S: f64 = 0.5;

#[derive(Debug, Clone, Default)]
pub struct MicClock {
    /// When sample 0 was recorded, in seconds.
    origin_s: Option<f64>,
}

impl MicClock {
    pub fn new() -> MicClock {
        MicClock::default()
    }

    /// A block ending at sample `total` arrived at `at_s`.
    pub fn observe(&mut self, total: u64, at_s: f64, rate: u32) {
        let candidate = at_s - total as f64 / f64::from(rate);
        self.origin_s = Some(match self.origin_s {
            None => candidate,
            Some(origin) if candidate <= origin => candidate,
            Some(origin) if candidate - origin > RESTART_S => candidate,
            Some(origin) => origin + (candidate - origin) * RISE,
        });
    }

    /// When sample `index` was recorded, once a block has been seen.
    pub fn time_of(&self, index: u64, rate: u32) -> Option<f64> {
        Some(self.origin_s? + index as f64 / f64::from(rate))
    }
}

/// Where the song was when something happened at `at_s`, given that it is
/// at `position_s` now (`now_s`) and has been playing without a jump since.
/// The mic delay setting (SPEC section 6, default 120 ms) is subtracted: it
/// is how long sound takes from the singer's mouth through the mic to us,
/// beyond what the timestamps already show.
pub fn song_time_of(at_s: f64, now_s: f64, position_s: f64, mic_delay_s: f64) -> f64 {
    position_s - (now_s - at_s) - mic_delay_s
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Blocks of 480 samples, each arriving 0 to 4 ms late.
    fn feed(clock: &mut MicClock, blocks: u64, true_rate: f64, start_s: f64) {
        let mut state: u32 = 7;
        for block in 1..=blocks {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let late = f64::from(state >> 24) / 255.0 * 0.004;
            let total = block * 480;
            clock.observe(total, start_s + total as f64 / true_rate + late, RATE);
        }
    }

    #[test]
    fn a_steady_mic_is_timed_to_the_millisecond() {
        let mut clock = MicClock::new();
        feed(&mut clock, 1000, 48_000.0, 5.0);
        let t = clock.time_of(480 * 1000, RATE).expect("seen");
        assert!((t - (5.0 + 10.0)).abs() < 0.001, "{t}");
    }

    #[test]
    fn a_fast_mic_is_followed() {
        // 100 ppm fast: after 10 minutes it is 60 ms ahead of a 48 kHz count.
        let mut clock = MicClock::new();
        let true_rate = 48_000.0 * 1.0001;
        feed(&mut clock, 60_000, true_rate, 0.0);
        let index = 60_000 * 480;
        let t = clock.time_of(index, RATE).expect("seen");
        let truth = index as f64 / true_rate;
        assert!((t - truth).abs() < 0.005, "off by {:.4} s", t - truth);
    }

    #[test]
    fn a_slow_mic_is_followed() {
        let mut clock = MicClock::new();
        let true_rate = 48_000.0 * 0.9999;
        feed(&mut clock, 60_000, true_rate, 0.0);
        let index = 60_000 * 480;
        let t = clock.time_of(index, RATE).expect("seen");
        let truth = index as f64 / true_rate;
        assert!((t - truth).abs() < 0.005, "off by {:.4} s", t - truth);
    }

    #[test]
    fn a_long_gap_restarts() {
        let mut clock = MicClock::new();
        clock.observe(480, 1.01, RATE);
        // The system slept for 3 s: the next block comes much later.
        clock.observe(960, 4.02, RATE);
        let t = clock.time_of(960, RATE).expect("seen");
        assert!((t - 4.02).abs() < 1e-9);
    }

    #[test]
    fn nothing_seen_no_time() {
        assert_eq!(MicClock::new().time_of(0, RATE), None);
    }

    #[test]
    fn song_time_counts_back_from_now() {
        // Sung 0.2 s ago, the song is at 30 s now: it was at 29.8, and the
        // mic delay moves it 0.12 s earlier still.
        let t = song_time_of(10.0, 10.2, 30.0, 0.12);
        assert!((t - 29.68).abs() < 1e-9);
    }
}
