//! Microphones: finding them, recording from them, and the pitch worker
//! each one gets. SPEC section 6.
//!
//! Three parts, as for playback:
//! - SDL's recording callback copies samples into a lock-free ring and
//!   notes how many have arrived and when. Nothing else (rule 3).
//! - A worker thread per mic times the samples (`MicClock`), finds the
//!   pitch (`PitchAnalyzer`) and sends results to the main thread.
//! - The main thread holds a `Mic` and takes the results each frame.
//!
//! Python comparison: the worker is a `threading.Thread`, the results come
//! through something like a `queue.Queue`, and dropping the `Mic` is like
//! calling `stop()` and `join()`.

use std::io::Read as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use rtrb::{Consumer, Producer, RingBuffer};
use sdl3::AudioSubsystem;
use sdl3::audio::{
    AudioDevice, AudioDeviceID, AudioFormat, AudioRecordingCallback, AudioSpec, AudioStream,
    AudioStreamWithCallback,
};

use super::mic_clock::MicClock;
use super::pitch::{DEFAULT_MIN_LEVEL, PitchAnalyzer, PitchStep, RATE};

/// The ring holds this much recording: the worker wakes every few ms.
const RING_SECONDS: f64 = 0.5;
/// Block stamps: one per callback, about 100 a second.
const STAMPS: usize = 256;
/// The callback reads at most this many samples at a time.
const SCRATCH: usize = 4096;
/// How often the worker looks for new samples.
const WORKER_WAIT: Duration = Duration::from_millis(5);

/// A recording device SDL knows about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicInfo {
    pub id: u32,
    pub name: String,
}

impl MicInfo {
    /// SPEC section 6: never pick a controller's built-in microphone by
    /// itself. PlayStation controllers have one.
    pub fn is_controller(&self) -> bool {
        is_controller_name(&self.name)
    }
}

fn is_controller_name(name: &str) -> bool {
    // Not plain "controller": sound cards are called that too
    // ("Starship/Matisse HD Audio Controller Analog Stereo").
    let name = name.to_lowercase();
    [
        "wireless controller",
        "dualsense",
        "dualshock",
        "gamepad",
        "joy-con",
        "xbox",
    ]
    .iter()
    .any(|word| name.contains(word))
}

/// Every recording device, in SDL's order.
pub fn list(audio: &AudioSubsystem) -> Vec<MicInfo> {
    let ids = match audio.audio_recording_device_ids() {
        Ok(ids) => ids,
        Err(error) => {
            tracing::warn!("could not list microphones: {error}");
            return Vec::new();
        }
    };
    ids.into_iter()
        .map(|id| MicInfo {
            id: id.id().0,
            name: id.name().unwrap_or_else(|_| "Microphone".to_owned()),
        })
        .collect()
}

/// One analysed step, timed on the playback's monotonic timer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    /// When it was sung, in seconds on the timer given to `Mic::open`.
    pub at_s: f64,
    /// MIDI note number, or `None` for no voice or no clear pitch.
    pub midi: Option<f32>,
    /// Louder than the sensitivity, pitch or not.
    pub loud: bool,
    /// Loudness, RMS from 0 to 1.
    pub level: f32,
    /// The loudest sample, 0 to 1: near 1 it clips (the mic test).
    pub peak: f32,
}

/// When a callback ran, and how many samples had arrived by its end.
#[derive(Debug, Clone, Copy)]
struct Stamp {
    total: u64,
    at_ns: u64,
}

struct Recorder {
    samples: Producer<f32>,
    stamps: Producer<Stamp>,
    /// Raw bytes from SDL, four per sample.
    bytes: Vec<u8>,
    total: u64,
    origin: Instant,
    dropped: Arc<AtomicU64>,
}

impl AudioRecordingCallback<f32> for Recorder {
    fn callback(&mut self, stream: &mut AudioStream, _available: i32) {
        // Rule 3: no allocation, locks, logs or I/O here. `bytes` was made
        // beforehand; reading the clock is a plain system call. (The sdl3
        // crate's `read_f32_samples` allocates on every call, so we read
        // bytes and convert them ourselves.)
        while let Ok(read) = stream.read(&mut self.bytes) {
            let count = read / 4;
            if count == 0 {
                break;
            }
            let room = self.samples.slots().min(count);
            if let Ok(chunk) = self.samples.write_chunk_uninit(room) {
                let samples = self.bytes[..room * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_ne_bytes(*b));
                chunk.fill_from_iter(samples);
            }
            if room < count {
                // The worker is behind: the rest is lost. Counted, and the
                // sample count still moves on so timing stays right.
                self.dropped
                    .fetch_add((count - room) as u64, Ordering::Relaxed);
            }
            self.total += count as u64;
            if read < self.bytes.len() {
                break;
            }
        }
        let at_ns = self.origin.elapsed().as_nanos() as u64;
        let _ = self.stamps.push(Stamp {
            total: self.total,
            at_ns,
        });
    }
}

/// A microphone that is recording. Dropping it stops the recording and its
/// worker.
pub struct Mic {
    pub info: MicInfo,
    results: Receiver<Heard>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    // Field order matters: the stream must close before the device.
    _stream: AudioStreamWithCallback<Recorder>,
    _device: AudioDevice,
    /// The latest loudness, for a level meter.
    level: f32,
    /// The quietest voice heard, as `f32` bits: the worker reads it.
    min_level: Arc<AtomicU32>,
}

impl Mic {
    /// Opens a microphone and starts its worker. Results are timed in
    /// seconds since `origin`, the playback's timer.
    pub fn open(audio: &AudioSubsystem, info: &MicInfo, origin: Instant) -> Result<Mic> {
        let spec = AudioSpec {
            freq: Some(RATE as i32),
            channels: Some(1),
            format: Some(AudioFormat::f32_sys()),
        };
        let id = AudioDeviceID::Device(sdl3::sys::audio::SDL_AudioDeviceID(info.id));
        let device = AudioDevice::open_recording(audio, Some(&id), &spec)
            .map_err(|e| anyhow!("could not open the microphone {}: {e}", info.name))?;

        let (samples, sample_reader) = RingBuffer::new((RING_SECONDS * f64::from(RATE)) as usize);
        let (stamps, stamp_reader) = RingBuffer::new(STAMPS);
        let dropped = Arc::new(AtomicU64::new(0));
        let recorder = Recorder {
            samples,
            stamps,
            bytes: vec![0; SCRATCH * 4],
            total: 0,
            origin,
            dropped: Arc::clone(&dropped),
        };
        let stream = device
            .open_recording_stream_with_callback(&spec, recorder)
            .map_err(|e| anyhow!("could not record from {}: {e}", info.name))?;

        let (sender, results) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let min_level = Arc::new(AtomicU32::new(DEFAULT_MIN_LEVEL.to_bits()));
        let worker_level = Arc::clone(&min_level);
        let name = info.name.clone();
        let worker = std::thread::Builder::new()
            .name("pitch worker".into())
            .spawn(move || {
                run_worker(
                    sample_reader,
                    stamp_reader,
                    sender,
                    worker_stop,
                    dropped,
                    worker_level,
                    &name,
                );
            })
            .context("could not start a pitch worker")?;

        stream
            .resume()
            .map_err(|e| anyhow!("could not start recording from {}: {e}", info.name))?;
        Ok(Mic {
            info: info.clone(),
            results,
            stop,
            worker: Some(worker),
            _stream: stream,
            _device: device,
            level: 0.0,
            min_level,
        })
    }

    /// Everything heard since the last call, oldest first.
    pub fn take(&mut self, out: &mut Vec<Heard>) {
        let before = out.len();
        out.extend(self.results.try_iter());
        if let Some(last) = out[before..].last() {
            self.level = last.level;
        }
    }

    /// How loud a voice must be, RMS from 0 to 1 (the "Sensitivity"
    /// setting through `settings::min_level`). Takes effect at once.
    pub fn set_min_level(&self, level: f32) {
        self.min_level.store(level.to_bits(), Ordering::Relaxed);
    }

    /// The latest loudness, 0 to 1.
    pub fn level(&self) -> f32 {
        self.level
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            // The worker wakes every few milliseconds, so this is short.
            let _ = worker.join();
        }
    }
}

fn run_worker(
    mut samples: Consumer<f32>,
    mut stamps: Consumer<Stamp>,
    results: Sender<Heard>,
    stop: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
    min_level: Arc<AtomicU32>,
    name: &str,
) {
    let mut clock = MicClock::new();
    let mut analyzer = PitchAnalyzer::new(DEFAULT_MIN_LEVEL);
    let mut level_now = DEFAULT_MIN_LEVEL;
    let mut steps: Vec<PitchStep> = Vec::new();
    let mut block: Vec<f32> = Vec::new();
    let mut reported_drops = 0;
    // Samples the analyser has been given, to keep its count in step with
    // the callback's when samples were dropped.
    let mut analysed: u64 = 0;
    while !stop.load(Ordering::Acquire) {
        let wanted = f32::from_bits(min_level.load(Ordering::Relaxed));
        if wanted != level_now {
            level_now = wanted;
            analyzer.set_min_level(wanted);
        }
        while let Ok(stamp) = stamps.pop() {
            clock.observe(stamp.total, stamp.at_ns as f64 / 1e9, RATE);
        }
        let lost = dropped.load(Ordering::Relaxed);
        if lost > reported_drops {
            tracing::warn!("{name}: {} samples lost", lost - reported_drops);
            // A gap in the sound: start the window afresh after it.
            analysed += lost - reported_drops;
            analyzer.reset();
            analyzer.set_total(analysed);
            reported_drops = lost;
        }
        let available = samples.slots();
        if available > 0
            && let Ok(chunk) = samples.read_chunk(available)
        {
            block.clear();
            block.extend(chunk);
            analysed += block.len() as u64;
            steps.clear();
            analyzer.push(&block, &mut steps);
            for step in &steps {
                let Some(at_s) = clock.time_of(step.sample, RATE) else {
                    continue;
                };
                let heard = Heard {
                    at_s,
                    midi: step.midi,
                    loud: step.loud,
                    level: step.level,
                    peak: step.peak,
                };
                if results.send(heard).is_err() {
                    return;
                }
            }
        }
        std::thread::sleep(WORKER_WAIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_mics_are_recognised() {
        assert!(is_controller_name("DualSense Wireless Controller Mono"));
        assert!(is_controller_name("Wireless Controller Analog Stereo"));
        assert!(!is_controller_name("Logitech USB Microphone Mono"));
        assert!(!is_controller_name("Built-in Audio Analog Stereo"));
        assert!(!is_controller_name(
            "Starship/Matisse HD Audio Controller Analog Stereo"
        ));
    }
}
