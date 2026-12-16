//! State shared by the main thread, the decoder thread and the audio
//! callback. Atomics only: the callback must never wait for a lock (rule 3).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, fence};
use std::time::Instant;

use crate::clock::AudioReport;

/// Which volume a track follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The full mix, or the instrumental of a song with separate tracks.
    Music,
    /// `#VOCALS`: the "Original singer" volume.
    Vocals,
}

pub struct Shared {
    /// The clock's zero: all times are seconds since this.
    pub origin: Instant,

    // The callback's latest report, as a seqlock: `sequence` is odd while
    // the callback writes, so a reader can tell a half-written report.
    sequence: AtomicU64,
    frames_handed: AtomicU64,
    report_at_ns: AtomicU64,
    chunk_frames: AtomicU32,

    pub paused: AtomicBool,

    /// Seeking: the decoder thread stores the target frame and bumps
    /// `seek_request`. The callback throws away what it has, starts counting
    /// from the target, and copies the number to `seek_done`.
    pub seek_request: AtomicU32,
    pub seek_done: AtomicU32,
    pub seek_frame: AtomicU64,

    /// One flag per track: the decoder has pushed its last sample.
    pub track_ended: Vec<AtomicBool>,
    /// True while every track has ended and the mixer has played it all.
    pub finished: AtomicBool,
    /// Callbacks that had to play some silence because the decoder was late.
    pub underruns: AtomicU64,
    /// The longest track's length in milliseconds, once the decoder thread
    /// has opened the files. 0 while unknown.
    pub duration_ms: AtomicU64,

    volumes: [AtomicU32; 2],
    /// The song's own gain, on every track: to make songs equally loud.
    gain: AtomicU32,
}

impl Shared {
    #[cfg(test)]
    pub fn new(track_count: usize, start_frame: u64) -> Self {
        Shared::with_origin(track_count, start_frame, Instant::now())
    }

    /// Times are counted from `origin`: a mic opened for an earlier
    /// playback keeps its timestamps meaningful.
    pub fn with_origin(track_count: usize, start_frame: u64, origin: Instant) -> Self {
        Shared {
            origin,
            sequence: AtomicU64::new(0),
            frames_handed: AtomicU64::new(start_frame),
            report_at_ns: AtomicU64::new(0),
            chunk_frames: AtomicU32::new(0),
            paused: AtomicBool::new(false),
            seek_request: AtomicU32::new(0),
            seek_done: AtomicU32::new(0),
            seek_frame: AtomicU64::new(start_frame),
            track_ended: (0..track_count).map(|_| AtomicBool::new(false)).collect(),
            finished: AtomicBool::new(false),
            underruns: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            volumes: [
                AtomicU32::new(1.0f32.to_bits()),
                AtomicU32::new(1.0f32.to_bits()),
            ],
            gain: AtomicU32::new(1.0f32.to_bits()),
        }
    }

    pub fn now_s(&self) -> f64 {
        self.origin.elapsed().as_secs_f64()
    }

    pub fn volume(&self, role: Role) -> f32 {
        f32::from_bits(self.volumes[role as usize].load(Ordering::Relaxed))
    }

    pub fn set_volume(&self, role: Role, volume: f32) {
        self.volumes[role as usize].store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn gain(&self) -> f32 {
        f32::from_bits(self.gain.load(Ordering::Relaxed))
    }

    /// 0 to 4: up to 12 dB louder.
    pub fn set_gain(&self, gain: f32) {
        self.gain
            .store(gain.clamp(0.0, 4.0).to_bits(), Ordering::Relaxed);
    }

    /// Called by the audio callback only: it is the single writer.
    pub fn publish(&self, frames_handed: u64, chunk_frames: u32) {
        let at_ns = self.origin.elapsed().as_nanos() as u64;
        let sequence = self.sequence.load(Ordering::Relaxed);
        self.sequence.store(sequence + 1, Ordering::Relaxed);
        fence(Ordering::Release);
        self.frames_handed.store(frames_handed, Ordering::Relaxed);
        self.report_at_ns.store(at_ns, Ordering::Relaxed);
        self.chunk_frames.store(chunk_frames, Ordering::Relaxed);
        self.sequence.store(sequence + 2, Ordering::Release);
    }

    /// The latest report. Retries if it catches the callback mid-write.
    pub fn report(&self) -> AudioReport {
        loop {
            let before = self.sequence.load(Ordering::Acquire);
            let frames_handed = self.frames_handed.load(Ordering::Relaxed);
            let at_ns = self.report_at_ns.load(Ordering::Relaxed);
            let chunk_frames = self.chunk_frames.load(Ordering::Relaxed);
            fence(Ordering::Acquire);
            let after = self.sequence.load(Ordering::Relaxed);
            if before == after && before.is_multiple_of(2) {
                return AudioReport {
                    frames_handed,
                    at_s: at_ns as f64 / 1e9,
                    chunk_frames,
                };
            }
            std::hint::spin_loop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn volumes_are_clamped() {
        let shared = Shared::new(1, 0);
        shared.set_volume(Role::Vocals, 1.5);
        assert_eq!(shared.volume(Role::Vocals), 1.0);
        shared.set_volume(Role::Music, 0.25);
        assert_eq!(shared.volume(Role::Music), 0.25);
    }

    /// A writer thread publishes reports where the chunk size is always the
    /// frame count's low bits. A torn read would break that link.
    #[test]
    fn reports_are_never_torn() {
        let shared = Arc::new(Shared::new(1, 0));
        let writer = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                for frames in 0..200_000u64 {
                    shared.publish(frames, (frames % 1000) as u32);
                }
            })
        };
        for _ in 0..200_000 {
            let report = shared.report();
            assert_eq!(u64::from(report.chunk_frames), report.frames_handed % 1000);
        }
        writer.join().expect("writer thread");
    }
}
