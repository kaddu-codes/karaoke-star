//! The song position, derived from the audio device. SPEC section 5.
//!
//! The audio callback reports how many frames of the song it has handed to
//! the device, and when. That count moves in steps of one device buffer
//! (about 10 ms), so between reports we extrapolate with a monotonic timer,
//! and `SmoothClock` folds in each new report gradually. During normal play
//! the position never goes backwards.
//!
//! Pure: no SDL, no threads. Times are seconds on a monotonic timer.

/// What the audio callback last reported.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioReport {
    /// Song frame just after the last data handed to the device.
    pub frames_handed: u64,
    /// When that callback ran, in seconds on the shared monotonic timer.
    pub at_s: f64,
    /// How many song frames that callback handed over. Zero while paused or
    /// starved: then there is nothing to extrapolate.
    pub chunk_frames: u32,
}

/// Where the song is right now according to the device, before smoothing.
///
/// `latency_frames` is how far behind the device's output is from the data
/// handed to it. We extrapolate at most one chunk past the report, so a late
/// callback can't make the position run ahead of the audio.
pub fn raw_position_s(report: AudioReport, latency_frames: u32, rate: u32, now_s: f64) -> f64 {
    let rate = f64::from(rate);
    let heard = report.frames_handed as f64 - f64::from(latency_frames);
    let chunk_s = f64::from(report.chunk_frames) / rate;
    let since_report = (now_s - report.at_s).clamp(0.0, chunk_s);
    (heard / rate + since_report).max(0.0)
}

/// A difference this large is a seek or a restart, not drift: jump to it.
const JUMP_THRESHOLD_S: f64 = 0.1;

/// How much of the remaining difference to remove at each update. At 60
/// updates a second this closes a 10 ms gap in about a tenth of a second,
/// without visible steps.
const CORRECTION: f64 = 0.1;

/// Turns the stepped raw position into a smooth one.
#[derive(Debug, Default)]
pub struct SmoothClock {
    shown_s: Option<f64>,
    last_update_s: f64,
}

impl SmoothClock {
    pub fn new() -> Self {
        Self::default()
    }

    /// Call once per frame with the raw position and the current time.
    /// `running` is false while paused or before the music starts.
    pub fn update(&mut self, raw_s: f64, now_s: f64, running: bool) -> f64 {
        let elapsed = (now_s - self.last_update_s).max(0.0);
        self.last_update_s = now_s;

        let Some(shown) = self.shown_s else {
            self.shown_s = Some(raw_s);
            return raw_s;
        };
        let predicted = if running { shown + elapsed } else { shown };
        let error = raw_s - predicted;

        let next = if error.abs() > JUMP_THRESHOLD_S {
            // A seek: the one case where the position may go backwards.
            raw_s
        } else if running {
            // Never backwards during normal play.
            (predicted + error * CORRECTION).max(shown)
        } else {
            shown
        };
        self.shown_s = Some(next);
        next
    }

    /// Forget the history, so the next update takes the raw position as is.
    pub fn reset(&mut self) {
        self.shown_s = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn report(frames: u64, at_s: f64, chunk: u32) -> AudioReport {
        AudioReport {
            frames_handed: frames,
            at_s,
            chunk_frames: chunk,
        }
    }

    #[test]
    fn latency_is_subtracted() {
        // 1 s handed over, 480 frames (10 ms) still in the device.
        let raw = raw_position_s(report(48_000, 5.0, 480), 480, RATE, 5.0);
        assert!((raw - 0.99).abs() < 1e-9);
    }

    #[test]
    fn extrapolates_up_to_one_chunk() {
        let r = report(48_000, 5.0, 480);
        let at_4ms = raw_position_s(r, 0, RATE, 5.004);
        assert!((at_4ms - 1.004).abs() < 1e-9);
        // A late callback: stop at the end of the chunk, don't run ahead.
        let late = raw_position_s(r, 0, RATE, 5.5);
        assert!((late - 1.010).abs() < 1e-9);
    }

    #[test]
    fn paused_report_does_not_move() {
        let r = report(48_000, 5.0, 0);
        assert_eq!(raw_position_s(r, 0, RATE, 9.0), 1.0);
    }

    #[test]
    fn never_negative() {
        assert_eq!(raw_position_s(report(100, 0.0, 0), 480, RATE, 0.0), 0.0);
    }

    /// Simulates a device that reports in 10 ms steps with up to 3 ms of
    /// jitter, read at 60 frames a second. The shown position must stay
    /// within 10 ms of the truth and never go backwards.
    #[test]
    fn smooth_and_monotonic_with_jittery_reports() {
        let mut clock = SmoothClock::new();
        let mut previous = 0.0;
        let mut worst_error: f64 = 0.0;
        for frame in 0..600 {
            let now = f64::from(frame) / 60.0;
            // The last report came at a multiple of 10 ms, plus jitter.
            let chunk_start = (now / 0.01).floor() * 0.01;
            let jitter = 0.003 * ((f64::from(frame) * 1.7).sin());
            let report_at = (chunk_start + jitter).min(now);
            let frames = (chunk_start * f64::from(RATE)) as u64 + 480;
            let raw = raw_position_s(report(frames, report_at, 480), 480, RATE, now);

            let shown = clock.update(raw, now, true);
            assert!(shown >= previous, "went backwards at frame {frame}");
            if frame > 10 {
                worst_error = worst_error.max((shown - now).abs());
            }
            previous = shown;
        }
        assert!(worst_error < 0.010, "worst error {worst_error}");
    }

    #[test]
    fn paused_stays_put() {
        let mut clock = SmoothClock::new();
        clock.update(10.0, 0.0, true);
        assert_eq!(clock.update(10.0, 1.0, false), 10.0);
        assert_eq!(clock.update(10.0, 2.0, false), 10.0);
    }

    #[test]
    fn seeks_jump_both_ways() {
        let mut clock = SmoothClock::new();
        clock.update(30.0, 0.0, true);
        assert_eq!(clock.update(5.0, 0.016, true), 5.0);
        assert_eq!(clock.update(60.0, 0.032, true), 60.0);
        // Also while paused.
        assert_eq!(clock.update(20.0, 0.048, false), 20.0);
    }

    #[test]
    fn small_backward_report_does_not_move_back() {
        let mut clock = SmoothClock::new();
        clock.update(10.0, 0.0, true);
        let shown = clock.update(9.99, 0.0, true);
        assert_eq!(shown, 10.0);
    }
}
