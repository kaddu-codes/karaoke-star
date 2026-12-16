//! The mixer: runs inside SDL's audio callback. SPEC section 5.
//!
//! Rule 3: nothing here allocates, locks, logs or does I/O. It reads samples
//! from lock-free ring buffers, adds them up with their volumes, and counts
//! the song frames it hands to the device. That count is the song clock.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use rtrb::Consumer;
use sdl3::audio::{AudioCallback, AudioStream};

use super::shared::{Role, Shared};
use crate::media::audio::OUTPUT_CHANNELS;

/// The most samples handed to SDL in one go. Bigger requests are split.
const SCRATCH_SAMPLES: usize = 4096 * OUTPUT_CHANNELS;

pub struct MixerTrack {
    pub samples: Consumer<f32>,
    pub role: Role,
}

pub struct Mixer {
    tracks: Vec<MixerTrack>,
    shared: Arc<Shared>,
    /// Song frame of the next sample we hand out.
    position: u64,
    seen_seek: u32,
    /// True after the start or a seek, until the first samples arrive. Being
    /// short of samples then is expected, not an underrun.
    refilling: bool,
}

impl Mixer {
    pub fn new(tracks: Vec<MixerTrack>, shared: Arc<Shared>, start_frame: u64) -> Self {
        Mixer {
            tracks,
            shared,
            position: start_frame,
            seen_seek: 0,
            refilling: true,
        }
    }

    /// Fills `out` (interleaved stereo) and returns how many song frames it
    /// used. The rest of `out` is silence.
    pub fn fill(&mut self, out: &mut [f32]) -> usize {
        out.fill(0.0);
        let shared = &self.shared;

        // A seek: drop the old samples and count from the new place.
        let seek = shared.seek_request.load(Ordering::Acquire);
        if seek != self.seen_seek {
            for track in &mut self.tracks {
                let old = track.samples.slots();
                if let Ok(chunk) = track.samples.read_chunk(old) {
                    chunk.commit_all();
                }
            }
            self.position = shared.seek_frame.load(Ordering::Acquire);
            self.seen_seek = seek;
            self.refilling = true;
            shared.seek_done.store(seek, Ordering::Release);
        }

        if shared.paused.load(Ordering::Acquire) {
            shared.publish(self.position, 0);
            return 0;
        }

        // Play as many frames as every unfinished track has ready, so that
        // vocals and instrumental stay in step. A finished track is silence.
        let wanted = out.len() / OUTPUT_CHANNELS;
        let mut ready = wanted;
        let mut any_playing = false;
        // A track playing its last samples: running short is no underrun.
        let mut draining = false;
        for (index, track) in self.tracks.iter().enumerate() {
            let available = track.samples.slots() / OUTPUT_CHANNELS;
            let ended = shared.track_ended[index].load(Ordering::Acquire);
            if ended && available == 0 {
                continue;
            }
            any_playing = true;
            draining |= ended;
            ready = ready.min(available);
        }
        shared.finished.store(!any_playing, Ordering::Release);
        if !any_playing {
            shared.publish(self.position, 0);
            return 0;
        }

        let frames = ready;
        let gain = shared.gain();
        for track in &mut self.tracks {
            let volume = shared.volume(track.role) * gain;
            let take = (frames * OUTPUT_CHANNELS).min(track.samples.slots());
            let Ok(chunk) = track.samples.read_chunk(take) else {
                continue;
            };
            let (first, second) = chunk.as_slices();
            for (slot, sample) in out.iter_mut().zip(first.iter().chain(second)) {
                *slot += sample * volume;
            }
            chunk.commit_all();
        }
        if frames < wanted && !draining && !self.refilling {
            shared.underruns.fetch_add(1, Ordering::Relaxed);
        }
        if frames > 0 {
            self.refilling = false;
        }

        self.position += frames as u64;
        shared.publish(self.position, frames as u32);
        frames
    }
}

/// Connects the mixer to SDL. SDL asks for `requested` samples; we hand
/// them over in pieces from a buffer made once, up front.
pub struct SdlMixer {
    mixer: Mixer,
    scratch: Box<[f32]>,
}

impl SdlMixer {
    pub fn new(mixer: Mixer) -> Self {
        SdlMixer {
            mixer,
            scratch: vec![0.0; SCRATCH_SAMPLES].into_boxed_slice(),
        }
    }
}

impl AudioCallback<f32> for SdlMixer {
    fn callback(&mut self, stream: &mut AudioStream, requested: i32) {
        let mut remaining = usize::try_from(requested).unwrap_or(0);
        // Whole frames only, so left and right never swap.
        remaining -= remaining % OUTPUT_CHANNELS;
        while remaining > 0 {
            let count = remaining.min(self.scratch.len());
            let piece = &mut self.scratch[..count];
            self.mixer.fill(piece);
            // SDL copies the samples. If that fails there is nothing useful
            // to do here (logging is not allowed), so the piece is skipped.
            let _ = stream.put_data_f32(piece);
            remaining -= count;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::{Producer, RingBuffer};

    fn setup(tracks: &[Role]) -> (Mixer, Vec<Producer<f32>>, Arc<Shared>) {
        let shared = Arc::new(Shared::new(tracks.len(), 0));
        let mut producers = Vec::new();
        let mut mixer_tracks = Vec::new();
        for &role in tracks {
            let (producer, consumer) = RingBuffer::new(1000);
            producers.push(producer);
            mixer_tracks.push(MixerTrack {
                samples: consumer,
                role,
            });
        }
        let mixer = Mixer::new(mixer_tracks, Arc::clone(&shared), 0);
        (mixer, producers, shared)
    }

    fn push(producer: &mut Producer<f32>, value: f32, frames: usize) {
        for _ in 0..frames * OUTPUT_CHANNELS {
            producer.push(value).expect("room in ring");
        }
    }

    #[test]
    fn plays_and_counts_frames() {
        let (mut mixer, mut producers, shared) = setup(&[Role::Music]);
        push(&mut producers[0], 0.5, 100);
        let mut out = [0.0; 40];
        assert_eq!(mixer.fill(&mut out), 20);
        assert!(out.iter().all(|&s| s == 0.5));
        assert_eq!(shared.report().frames_handed, 20);
        assert_eq!(shared.report().chunk_frames, 20);
    }

    #[test]
    fn mixes_with_volumes() {
        let (mut mixer, mut producers, shared) = setup(&[Role::Music, Role::Vocals]);
        push(&mut producers[0], 0.5, 10);
        push(&mut producers[1], 0.4, 10);
        shared.set_volume(Role::Vocals, 0.5);
        let mut out = [0.0; 4];
        mixer.fill(&mut out);
        assert!(out.iter().all(|&s| (s - 0.7).abs() < 1e-6), "{out:?}");
    }

    #[test]
    fn the_songs_gain_scales_every_track() {
        let (mut mixer, mut producers, shared) = setup(&[Role::Music, Role::Vocals]);
        push(&mut producers[0], 0.5, 10);
        push(&mut producers[1], 0.4, 10);
        shared.set_volume(Role::Vocals, 0.5);
        shared.set_gain(2.0);
        let mut out = [0.0; 4];
        mixer.fill(&mut out);
        assert!(out.iter().all(|&s| (s - 1.4).abs() < 1e-6), "{out:?}");
    }

    #[test]
    fn starved_plays_silence_and_counts_only_real_frames() {
        let (mut mixer, mut producers, shared) = setup(&[Role::Music]);
        push(&mut producers[0], 0.5, 15);
        let mut out = [0.0; 20];
        assert_eq!(mixer.fill(&mut out), 10);
        assert_eq!(mixer.fill(&mut out), 5);
        assert_eq!(&out[10..], &[0.0; 10]);
        assert_eq!(shared.underruns.load(Ordering::Relaxed), 1);
        assert_eq!(shared.report().frames_handed, 15);
    }

    #[test]
    fn waiting_after_start_or_seek_is_no_underrun() {
        let (mut mixer, mut producers, shared) = setup(&[Role::Music]);
        let mut out = [0.0; 20];
        mixer.fill(&mut out);
        push(&mut producers[0], 0.5, 3);
        mixer.fill(&mut out);
        assert_eq!(shared.underruns.load(Ordering::Relaxed), 0);

        shared.seek_request.store(1, Ordering::Release);
        mixer.fill(&mut out);
        mixer.fill(&mut out);
        assert_eq!(shared.underruns.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn tracks_stay_in_step() {
        let (mut mixer, mut producers, _) = setup(&[Role::Music, Role::Vocals]);
        push(&mut producers[0], 0.1, 50);
        push(&mut producers[1], 0.1, 8);
        let mut out = [0.0; 40];
        assert_eq!(mixer.fill(&mut out), 8);
        // The music track still holds the rest.
        assert_eq!(producers[0].slots(), 1000 - 42 * OUTPUT_CHANNELS);
    }

    #[test]
    fn paused_holds_position() {
        let (mut mixer, mut producers, shared) = setup(&[Role::Music]);
        push(&mut producers[0], 0.5, 50);
        let mut out = [0.0; 20];
        mixer.fill(&mut out);
        shared.paused.store(true, Ordering::Release);
        assert_eq!(mixer.fill(&mut out), 0);
        assert!(out.iter().all(|&s| s == 0.0));
        assert_eq!(shared.report().frames_handed, 10);
        assert_eq!(shared.report().chunk_frames, 0);
    }

    #[test]
    fn seek_drops_old_samples_and_moves_position() {
        let (mut mixer, mut producers, shared) = setup(&[Role::Music]);
        push(&mut producers[0], 0.5, 50);
        shared.seek_frame.store(48_000, Ordering::Release);
        shared.seek_request.store(1, Ordering::Release);
        let mut out = [0.0; 20];
        assert_eq!(mixer.fill(&mut out), 0, "old samples must be gone");
        assert_eq!(shared.seek_done.load(Ordering::Acquire), 1);
        push(&mut producers[0], 0.25, 10);
        mixer.fill(&mut out);
        assert_eq!(out[0], 0.25);
        assert_eq!(shared.report().frames_handed, 48_010);
    }

    #[test]
    fn finished_when_all_tracks_ended_and_played() {
        let (mut mixer, mut producers, shared) = setup(&[Role::Music, Role::Vocals]);
        push(&mut producers[0], 0.5, 4);
        shared.track_ended[0].store(true, Ordering::Release);
        shared.track_ended[1].store(true, Ordering::Release);
        let mut out = [0.0; 20];
        // Vocals ended empty: music alone plays its last frames.
        assert_eq!(mixer.fill(&mut out), 4);
        assert!(!shared.finished.load(Ordering::Acquire));
        assert_eq!(mixer.fill(&mut out), 0);
        assert!(shared.finished.load(Ordering::Acquire));
    }
}
