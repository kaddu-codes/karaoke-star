//! The audio decoder thread: keeps each track's ring buffer full and handles
//! seeks. SPEC section 3, "Threads".

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use rtrb::Producer;
use tracing::{debug, warn};

use super::beats::{Beat, BeatFinder};
use super::shared::Shared;
use super::tap::Tap;
use crate::media::audio::{AudioDecoder, OUTPUT_CHANNELS, OUTPUT_RATE};

pub enum Command {
    Seek(f64),
    Stop,
}

/// When there is nothing to decode, wait this long for a command.
const IDLE_WAIT: Duration = Duration::from_millis(5);

/// How long a seek waits for the callback to drop the old samples. The
/// callback runs every few milliseconds; if it doesn't, the device is gone
/// and waiting longer won't help.
const SEEK_HANDSHAKE_TIMEOUT: Duration = Duration::from_millis(500);

pub struct TrackSource {
    pub path: PathBuf,
    pub producer: Producer<f32>,
}

struct Track {
    path: PathBuf,
    decoder: Option<AudioDecoder>,
    producer: Producer<f32>,
    /// Decoded samples that didn't fit in the ring yet.
    pending: Vec<f32>,
    pending_start: usize,
    /// Song frame of the next sample to decode.
    next_frame: u64,
    /// No more samples to decode: end of file, `#END` or an error.
    source_done: bool,
    /// The first track's beat, found as it is decoded.
    beats: Option<(BeatFinder, Sender<Beat>)>,
    /// The first track's sound goes here too, for the visualiser.
    tap: Option<Arc<Tap>>,
}

pub struct Settings {
    pub start_s: f64,
    pub end_s: Option<f64>,
    /// Seconds of silence before `start_s`. The frames the callback counts
    /// run this far ahead of song time (`Playback::start_on`).
    pub lead_s: f64,
    /// Where the first track's beat goes, each time it is found again.
    pub beats: Sender<Beat>,
    /// Where the first track's sound goes, for the visualiser.
    pub tap: Arc<Tap>,
}

/// The thread's body. Returns when told to stop or when the main thread
/// goes away.
pub fn run(
    sources: Vec<TrackSource>,
    shared: Arc<Shared>,
    settings: Settings,
    commands: Receiver<Command>,
) {
    let end_frame = settings.end_s.map(seconds_to_frame);
    let mut beats = Some(settings.beats);
    let mut tap = Some(settings.tap);
    let mut tracks: Vec<Track> = sources
        .into_iter()
        .map(|source| {
            let decoder = match AudioDecoder::open(&source.path) {
                Ok(decoder) => Some(decoder),
                Err(error) => {
                    warn!("{error:#}");
                    None
                }
            };
            Track {
                path: source.path,
                decoder,
                producer: source.producer,
                pending: Vec::new(),
                pending_start: 0,
                next_frame: 0,
                source_done: false,
                beats: beats.take().map(|send| (BeatFinder::new(0), send)),
                tap: tap.take(),
            }
        })
        .collect();
    for track in &mut tracks {
        if let Some(decoder) = &track.decoder {
            debug!(
                "audio {}: {:.1} s",
                track.path.display(),
                decoder.duration_s().unwrap_or(0.0)
            );
        }
        start_at(track, settings.start_s, settings.lead_s);
    }
    let longest_s = tracks
        .iter()
        .filter_map(|t| t.decoder.as_ref().and_then(AudioDecoder::duration_s))
        .fold(0.0, f64::max);
    shared
        .duration_ms
        .store((longest_s * 1000.0).round() as u64, Ordering::Release);

    loop {
        match commands.try_recv() {
            Ok(Command::Seek(seconds)) => seek(&mut tracks, &shared, seconds, settings.lead_s),
            Ok(Command::Stop) | Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {}
        }

        let mut busy = false;
        for (index, track) in tracks.iter_mut().enumerate() {
            busy |= pump(track, end_frame);
            let ended = track.source_done && track.pending_start >= track.pending.len();
            shared.track_ended[index].store(ended, Ordering::Release);
        }

        if !busy {
            match commands.recv_timeout(IDLE_WAIT) {
                Ok(Command::Seek(seconds)) => {
                    seek(&mut tracks, &shared, seconds, settings.lead_s);
                }
                Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

fn seconds_to_frame(seconds: f64) -> u64 {
    (seconds.max(0.0) * f64::from(OUTPUT_RATE)).round() as u64
}

/// Positions a track's decoder at `seconds`, after `silence_s` of silence,
/// without talking to the callback. Used at the start, and inside `seek`
/// once the callback has let go of the old samples.
fn start_at(track: &mut Track, seconds: f64, silence_s: f64) {
    // The silence goes in the ring like decoded samples, ahead of them.
    track.pending.clear();
    track
        .pending
        .resize(seconds_to_frame(silence_s) as usize * OUTPUT_CHANNELS, 0.0);
    track.pending_start = 0;
    track.next_frame = seconds_to_frame(seconds);
    track.source_done = track.decoder.is_none();
    if let Some((finder, _)) = &mut track.beats {
        *finder = BeatFinder::new(track.next_frame);
    }
    if seconds > 0.0
        && let Some(decoder) = &mut track.decoder
        && let Err(error) = decoder.seek(seconds)
    {
        warn!("{}: {error:#}", track.path.display());
        track.source_done = true;
    }
}

/// `seconds` may be before 0, down to `-lead_s`: that part is silence.
fn seek(tracks: &mut [Track], shared: &Shared, seconds: f64, lead_s: f64) {
    // Tracks are no longer "ended" once we jump back; say so first, so the
    // mixer never sees an empty, ended ring and stops the song.
    for flag in &shared.track_ended {
        flag.store(false, Ordering::Release);
    }
    shared
        .seek_frame
        .store(seconds_to_frame(seconds + lead_s), Ordering::Release);
    let request = shared.seek_request.load(Ordering::Acquire).wrapping_add(1);
    shared.seek_request.store(request, Ordering::Release);

    // Wait until the callback has dropped the old samples.
    let started = Instant::now();
    while shared.seek_done.load(Ordering::Acquire) != request {
        if started.elapsed() > SEEK_HANDSHAKE_TIMEOUT {
            warn!("the audio device did not answer the seek");
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }

    for track in tracks {
        start_at(track, seconds.max(0.0), -seconds);
    }
}

/// Moves samples into the ring, decoding more when needed. Returns true if
/// it did any work, so the loop knows whether to rest.
fn pump(track: &mut Track, end_frame: Option<u64>) -> bool {
    let mut busy = false;
    loop {
        if track.pending_start < track.pending.len() {
            let (pushed, rest) = track
                .producer
                .push_partial_slice(&track.pending[track.pending_start..]);
            track.pending_start += pushed.len();
            busy |= !pushed.is_empty();
            if !rest.is_empty() {
                return busy; // The ring is full.
            }
        }
        if track.source_done {
            return busy;
        }
        let Some(decoder) = &mut track.decoder else {
            track.source_done = true;
            return busy;
        };

        track.pending.clear();
        track.pending_start = 0;
        match decoder.read(&mut track.pending) {
            Ok(true) => {}
            Ok(false) => track.source_done = true,
            Err(error) => {
                warn!("{}: {error:#}", track.path.display());
                track.source_done = true;
            }
        }
        busy = true;

        // Stop at `#END`.
        let frames = (track.pending.len() / OUTPUT_CHANNELS) as u64;
        if let Some(end) = end_frame
            && track.next_frame + frames >= end
        {
            let keep = end.saturating_sub(track.next_frame) as usize;
            track.pending.truncate(keep * OUTPUT_CHANNELS);
            track.source_done = true;
        }
        if let Some((finder, send)) = &mut track.beats
            && let Some(beat) = finder.push(&track.pending)
        {
            let _ = send.send(beat);
        }
        if let Some(tap) = &track.tap {
            tap.push(track.next_frame, &track.pending);
        }
        track.next_frame += frames;
    }
}
