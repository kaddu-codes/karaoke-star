//! Audio output: plays a song's tracks and provides the song clock.
//! SPEC section 5.
//!
//! Three parts talk through `Shared` and lock-free ring buffers:
//! - the decoder thread (`decode.rs`) fills one ring per track,
//! - SDL's audio callback runs the mixer (`mixer.rs`) and counts frames,
//! - the main thread holds a `Playback` and reads the position.

pub mod beats;
mod decode;
pub mod effects;
pub mod loudness;
pub mod mic;
pub mod mic_clock;
mod mixer;
pub mod pitch;
mod shared;
mod tap;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow};
use rtrb::RingBuffer;
use sdl3::AudioSubsystem;
use sdl3::audio::{AudioDevice, AudioFormat, AudioSpec, AudioStreamWithCallback};
use tracing::{debug, info};

use crate::clock::{SmoothClock, raw_position_s};
use crate::media::audio::{OUTPUT_CHANNELS, OUTPUT_RATE};
use decode::{Command, Settings, TrackSource};
use mixer::{Mixer, MixerTrack, SdlMixer};
pub use shared::Role;
use shared::Shared;
use tap::Tap;

/// Each track's ring holds this much audio. The decoder thread wakes every
/// few milliseconds, so half a second is plenty of margin.
const RING_SECONDS: f64 = 0.5;

/// One file to play.
#[derive(Debug, Clone)]
pub struct TrackFile {
    pub path: PathBuf,
    pub role: Role,
}

/// The names of the sound outputs, for the "Output" setting.
pub fn output_names(audio: &AudioSubsystem) -> Vec<String> {
    match audio.audio_playback_device_ids() {
        Ok(ids) => ids.into_iter().filter_map(|id| id.name().ok()).collect(),
        Err(error) => {
            tracing::warn!("could not list sound outputs: {error}");
            Vec::new()
        }
    }
}

/// A song that is playing. Dropping it stops the sound and the thread.
pub struct Playback {
    shared: Arc<Shared>,
    commands: Sender<Command>,
    decoder_thread: Option<JoinHandle<()>>,
    // Field order matters: the stream must close before the device.
    _stream: AudioStreamWithCallback<SdlMixer>,
    _device: AudioDevice,
    latency_frames: u32,
    clock: SmoothClock,
    has_vocals: bool,
    /// The music's beat, found by the decoder as it goes.
    beats: Receiver<beats::Beat>,
    beat: Option<beats::Beat>,
    /// The music as decoded, for the visualiser.
    tap: Arc<Tap>,
    /// Seconds of silence played before `start_s` (the lead-in). The frames
    /// the mixer counts run this far ahead of song time, so they never go
    /// below zero.
    lead_s: f64,
}

impl Playback {
    /// Starts playing `tracks` from `start_s`, stopping at `end_s`.
    /// Opening the files happens on the decoder thread, so this returns at
    /// once; a file that can't be opened is logged and plays as silence.
    pub fn start(
        audio: &AudioSubsystem,
        tracks: &[TrackFile],
        start_s: f64,
        end_s: Option<f64>,
    ) -> Result<Self> {
        Playback::start_with_origin(audio, tracks, start_s, end_s, std::time::Instant::now())
    }

    /// Like `start`, with times counted from `origin`, such as an earlier
    /// playback's: mics opened then stay in step (`Playback::origin`).
    pub fn start_with_origin(
        audio: &AudioSubsystem,
        tracks: &[TrackFile],
        start_s: f64,
        end_s: Option<f64>,
        origin: std::time::Instant,
    ) -> Result<Self> {
        Playback::start_on(audio, tracks, (start_s, end_s), 0.0, origin, None)
    }

    /// Like `start_with_origin`, on the output named `output` (the
    /// "Output" setting). One that isn't there plays on the system's.
    /// `lead_s` seconds of silence come first: the position starts at
    /// `start_s - lead_s` and reaches `start_s` as the music begins.
    pub fn start_on(
        audio: &AudioSubsystem,
        tracks: &[TrackFile],
        (start_s, end_s): (f64, Option<f64>),
        lead_s: f64,
        origin: std::time::Instant,
        output: Option<&str>,
    ) -> Result<Self> {
        let start_s = start_s.max(0.0);
        let lead_s = lead_s.max(0.0);
        // Frames count from `lead_s` before song time 0, so the start in
        // frames is `start_s - lead_s + lead_s`.
        let start_frame = (start_s * f64::from(OUTPUT_RATE)).round() as u64;
        let shared = Arc::new(Shared::with_origin(tracks.len(), start_frame, origin));

        let ring_samples = (RING_SECONDS * f64::from(OUTPUT_RATE)) as usize * OUTPUT_CHANNELS;
        let mut sources = Vec::new();
        let mut mixer_tracks = Vec::new();
        for track in tracks {
            let (producer, consumer) = RingBuffer::new(ring_samples);
            sources.push(TrackSource {
                path: track.path.clone(),
                producer,
            });
            mixer_tracks.push(MixerTrack {
                samples: consumer,
                role: track.role,
            });
        }

        let spec = AudioSpec {
            freq: Some(OUTPUT_RATE as i32),
            channels: Some(OUTPUT_CHANNELS as i32),
            format: Some(AudioFormat::f32_sys()),
        };
        let chosen = output.and_then(|name| {
            let found = audio
                .audio_playback_device_ids()
                .ok()?
                .into_iter()
                .find(|id| id.name().is_ok_and(|n| n == name));
            if found.is_none() {
                info!("the sound output {name} is not there: using the system's");
            }
            found
        });
        let device = AudioDevice::open_playback(audio, chosen.as_ref(), &spec)
            .map_err(|e| anyhow!("could not open the sound output: {e}"))?;
        let latency_frames = match device.format() {
            Ok((device_spec, Some(frames))) => {
                // The device's buffer, in our 48 kHz frames.
                let device_rate = device_spec.freq.unwrap_or(OUTPUT_RATE as i32).max(1);
                let ours = i64::from(frames) * i64::from(OUTPUT_RATE) / i64::from(device_rate);
                info!(
                    "sound output: {} Hz, {} frames per buffer ({:.1} ms)",
                    device_rate,
                    frames,
                    ours as f64 * 1000.0 / f64::from(OUTPUT_RATE)
                );
                u32::try_from(ours).unwrap_or(0)
            }
            _ => 0,
        };

        let mixer = SdlMixer::new(Mixer::new(mixer_tracks, Arc::clone(&shared), start_frame));
        let stream = device
            .open_playback_stream_with_callback(&spec, mixer)
            .map_err(|e| anyhow!("could not start the sound output: {e}"))?;

        let (commands, receiver) = mpsc::channel();
        let (beat_sender, beats) = mpsc::channel();
        let tap = Arc::new(Tap::new());
        let settings = Settings {
            start_s,
            end_s,
            lead_s,
            beats: beat_sender,
            tap: Arc::clone(&tap),
        };
        let thread_shared = Arc::clone(&shared);
        let decoder_thread = std::thread::Builder::new()
            .name("audio decoder".into())
            .spawn(move || decode::run(sources, thread_shared, settings, receiver))
            .context("could not start the audio decoder thread")?;

        stream
            .resume()
            .map_err(|e| anyhow!("could not start the sound output: {e}"))?;

        Ok(Playback {
            has_vocals: tracks.iter().any(|t| t.role == Role::Vocals),
            shared,
            commands,
            decoder_thread: Some(decoder_thread),
            _stream: stream,
            _device: device,
            latency_frames,
            clock: SmoothClock::new(),
            beats,
            beat: None,
            tap,
            lead_s,
        })
    }

    /// The timer the clock runs on. Microphone results are timed on it too.
    pub fn origin(&self) -> std::time::Instant {
        self.shared.origin
    }

    /// Seconds on that timer now.
    pub fn now_s(&self) -> f64 {
        self.shared.now_s()
    }

    pub fn is_paused(&self) -> bool {
        self.shared.paused.load(Ordering::Acquire)
    }

    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Release);
    }

    /// Jumps to a song time. The position follows once the device has the
    /// new samples, a few milliseconds later.
    pub fn seek(&mut self, seconds: f64) {
        debug!("seek to {seconds:.3} s");
        let _ = self.commands.send(Command::Seek(seconds.max(-self.lead_s)));
    }

    /// The silence before the music, in seconds (`start_on`).
    pub fn lead_s(&self) -> f64 {
        self.lead_s
    }

    /// The song position in seconds. Call once per frame: it smooths the
    /// steps of the device's reports.
    pub fn position_s(&mut self) -> f64 {
        let now = self.shared.now_s();
        let report = self.shared.report();
        let raw = raw_position_s(report, self.latency_frames, OUTPUT_RATE, now) - self.lead_s;
        let running = !self.is_paused() && report.chunk_frames > 0;
        self.clock.update(raw, now, running)
    }

    /// The last beat of the music at or before song time `t`, once the
    /// decoder has found one (`audio::beats`); `None` in music without a
    /// clear beat.
    pub fn beat_before(&mut self, t: f64) -> Option<f64> {
        while let Ok(beat) = self.beats.try_recv() {
            self.beat = Some(beat);
        }
        self.beat.map(|beat| beat.last_before(t))
    }

    /// Fills `out` with the music (mono) around song time `t`: silence
    /// where there is none, or none decoded yet.
    pub fn sound_around(&self, t: f64, out: &mut [f32]) {
        self.tap.around(t, out);
    }

    /// True once every track has played to its end (or to `#END`).
    pub fn is_finished(&self) -> bool {
        self.shared.finished.load(Ordering::Acquire)
    }

    /// How long the audio is, once the decoder thread knows.
    pub fn duration_s(&self) -> Option<f64> {
        let ms = self.shared.duration_ms.load(Ordering::Acquire);
        (ms > 0).then_some(ms as f64 / 1000.0)
    }

    /// How often the decoder fell behind. Should stay at 0.
    pub fn underruns(&self) -> u64 {
        self.shared.underruns.load(Ordering::Relaxed)
    }

    /// The estimated delay between handing samples to the device and
    /// hearing them. The clock subtracts it.
    pub fn latency_s(&self) -> f64 {
        f64::from(self.latency_frames) / f64::from(OUTPUT_RATE)
    }

    /// A separate `#VOCALS` track plays: "Original singer" works.
    pub fn has_vocals(&self) -> bool {
        self.has_vocals
    }

    pub fn set_volume(&self, role: Role, volume: f32) {
        self.shared.set_volume(role, volume);
    }

    /// Scales every track: the song's gain to play as loud as the others
    /// (`loudness::gain`), 1 to leave it.
    pub fn set_gain(&self, gain: f32) {
        self.shared.set_gain(gain);
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(thread) = self.decoder_thread.take() {
            let _ = thread.join();
        }
    }
}
