//! The song's video, decoded on its own thread. SPEC section 5.
//!
//! The interface is small on purpose: `open`, `seek`, `frame_at(time)`.
//! The decoder thread fills a short queue; `frame_at` shows the newest
//! frame at or before the time it is asked for and drops the ones it
//! passed. The time always comes from the audio clock (rule 1), so the
//! video can't drift: at worst it lags, and then it seeks.
//!
//! Python comparison: the thread is like a `threading.Thread` feeding a
//! `queue.Queue(maxsize=4)`; `sync_channel` is that bounded queue.

mod decode;
pub mod sync;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{
    self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, TrySendError,
};
use std::time::Duration;

use anyhow::{Context, Result};
use tracing::{debug, warn};

pub use decode::VideoFrame;
use decode::{Decoded, VideoDecoder};
use sync::{Situation, seek_target};

/// Decoded frames waiting to be shown. A 1080p frame is 3 MB.
const QUEUE_FRAMES: usize = 4;
/// While the queue is full, look for commands this often.
const IDLE_WAIT: Duration = Duration::from_millis(5);
/// The decoder skips converting frames this far behind the audio.
const LATE_S: f64 = 0.05;

/// Why there is no video to show.
#[derive(Debug, Clone, PartialEq)]
pub enum VideoError {
    /// The file has no video stream.
    NoVideo,
    /// FFmpeg on this machine can't decode it. The codec's name.
    MissingCodec(String),
    Other(String),
}

impl std::fmt::Display for VideoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VideoError::NoVideo => write!(f, "the file has no video"),
            VideoError::MissingCodec(name) => write!(f, "FFmpeg can't decode {name} video"),
            VideoError::Other(message) => write!(f, "{message}"),
        }
    }
}

enum Command {
    Seek { video_s: f64, generation: u64 },
}

enum Message {
    Frame(VideoFrame),
    Ended { generation: u64 },
    Failed(VideoError),
}

/// A video that is open. Dropping it stops its thread.
pub struct Video {
    path: PathBuf,
    commands: Sender<Command>,
    messages: Receiver<Message>,
    /// Where the video should be, for the decoder to skip late frames.
    /// An `f64` stored as bits: atomics only hold integers.
    wanted: Arc<AtomicU64>,
    generation: u64,
    shown: Option<Arc<VideoFrame>>,
    next: Option<VideoFrame>,
    seeking_to: Option<f64>,
    ended: bool,
    error: Option<VideoError>,
    error_taken: bool,
}

impl Video {
    /// Starts decoding from `start_s`. Opening the file happens on the
    /// thread, so this returns at once; problems come from `error`.
    pub fn open(path: &Path, start_s: f64) -> Result<Video> {
        let (commands, command_receiver) = mpsc::channel();
        let (message_sender, messages) = mpsc::sync_channel(QUEUE_FRAMES);
        let wanted = Arc::new(AtomicU64::new(start_s.to_bits()));
        let thread_path = path.to_path_buf();
        let thread_wanted = Arc::clone(&wanted);
        // The thread is not joined: when `Video` is dropped, its channels
        // close and the thread ends on its own, without making the main
        // thread wait for a slow file.
        std::thread::Builder::new()
            .name("video decoder".into())
            .spawn(move || {
                run(
                    &thread_path,
                    start_s,
                    command_receiver,
                    message_sender,
                    thread_wanted,
                );
            })
            .context("could not start the video decoder thread")?;
        Ok(Video {
            path: path.to_path_buf(),
            commands,
            messages,
            wanted,
            generation: 0,
            shown: None,
            next: None,
            seeking_to: Some(start_s.max(0.0)),
            ended: false,
            error: None,
            error_taken: false,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Jumps to a video time. Normally not needed: `frame_at` seeks by
    /// itself when the time jumps.
    pub fn seek(&mut self, video_s: f64) {
        let video_s = video_s.max(0.0);
        self.generation += 1;
        self.seeking_to = Some(video_s);
        self.next = None;
        self.ended = false;
        debug!("video seek to {video_s:.3} s");
        let _ = self.commands.send(Command::Seek {
            video_s,
            generation: self.generation,
        });
    }

    /// The frame to show at video time `video_s`: the newest one at or
    /// before it. `None` until the first frame is decoded, before the video
    /// starts, or if it can't be played.
    pub fn frame_at(&mut self, video_s: f64) -> Option<Arc<VideoFrame>> {
        if self.error.is_some() {
            return None;
        }
        self.wanted.store(video_s.to_bits(), Ordering::Relaxed);
        loop {
            if self.next.is_none() && !self.receive() {
                break;
            }
            match self.next.take() {
                // Anything we pass over here was late and is dropped.
                Some(frame) if frame.time_s <= video_s => self.shown = Some(Arc::new(frame)),
                other => {
                    self.next = other;
                    break;
                }
            }
        }
        let situation = Situation {
            wanted_s: video_s,
            shown_s: self.shown.as_ref().map(|f| f.time_s),
            next_s: self.next.as_ref().map(|f| f.time_s),
            seeking_to: self.seeking_to,
            ended: self.ended,
        };
        if let Some(target) = seek_target(situation) {
            self.seek(target);
        }
        // Before the video starts there is nothing to show. Just after a
        // rewind the shown frame is from the future, which is better than
        // nothing for the moment until the seek lands.
        if video_s < 0.0 {
            return None;
        }
        self.shown.clone()
    }

    /// Takes one message from the thread. Returns false if there was none.
    fn receive(&mut self) -> bool {
        loop {
            match self.messages.try_recv() {
                Ok(Message::Frame(frame)) if frame.generation == self.generation => {
                    self.seeking_to = None;
                    self.next = Some(frame);
                    return true;
                }
                // From before the last seek.
                Ok(Message::Frame(_)) => continue,
                Ok(Message::Ended { generation }) if generation == self.generation => {
                    self.seeking_to = None;
                    self.ended = true;
                    return false;
                }
                Ok(Message::Ended { .. }) => continue,
                Ok(Message::Failed(error)) => {
                    warn!("video {}: {error}", self.path.display());
                    self.error = Some(error);
                    return false;
                }
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    if self.error.is_none() {
                        self.error = Some(VideoError::Other("the video decoder stopped".into()));
                    }
                    return false;
                }
            }
        }
    }

    /// True while a frame is on its way that will change the picture: after
    /// opening or seeking. The screen keeps drawing until it arrives.
    pub fn waiting(&self) -> bool {
        self.error.is_none() && self.seeking_to.is_some()
    }

    /// True once the video turned out not to be playable.
    pub fn failed(&self) -> bool {
        self.error.is_some()
    }

    /// Why the video can't be played, the first time it is asked.
    pub fn take_error(&mut self) -> Option<VideoError> {
        if self.error_taken {
            return None;
        }
        let error = self.error.clone()?;
        self.error_taken = true;
        Some(error)
    }
}

/// The decoder thread.
fn run(
    path: &Path,
    start_s: f64,
    commands: Receiver<Command>,
    messages: SyncSender<Message>,
    wanted: Arc<AtomicU64>,
) {
    let mut decoder = match VideoDecoder::open(path) {
        Ok(decoder) => decoder,
        Err(error) => {
            let _ = messages.send(Message::Failed(error));
            return;
        }
    };
    let mut generation = 0;
    if start_s > 0.0
        && let Err(error) = decoder.seek(start_s)
    {
        warn!("video {}: {error}", path.display());
    }

    // A message that didn't fit into the queue yet.
    let mut pending: Option<Message> = None;
    let mut ended = false;
    loop {
        // Commands first: a seek makes everything pending stale.
        let command = if pending.is_some() || ended {
            match commands.recv_timeout(IDLE_WAIT) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match commands.try_recv() {
                Ok(command) => Some(command),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        };
        if let Some(Command::Seek {
            video_s,
            generation: new,
        }) = command
        {
            generation = new;
            pending = None;
            ended = false;
            if let Err(error) = decoder.seek(video_s) {
                // Some files can't seek. Carry on from where we are.
                warn!("video {}: {error}", path.display());
            }
        }

        if pending.is_none() && !ended {
            let late_before = f64::from_bits(wanted.load(Ordering::Relaxed)) - LATE_S;
            pending = match decoder.next(late_before) {
                Ok(Decoded::Frame(mut frame)) => {
                    frame.generation = generation;
                    Some(Message::Frame(frame))
                }
                Ok(Decoded::Dropped) => None,
                Ok(Decoded::End) => {
                    ended = true;
                    Some(Message::Ended { generation })
                }
                Err(error) => {
                    let _ = messages.send(Message::Failed(error));
                    return;
                }
            };
        }

        if let Some(message) = pending.take() {
            match messages.try_send(message) {
                Ok(()) => {}
                Err(TrySendError::Full(message)) => pending = Some(message),
                Err(TrySendError::Disconnected(_)) => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rule 5: a missing or broken file is an error to show, never a crash.
    #[test]
    fn unplayable_files_report_an_error() {
        crate::media::init().expect("FFmpeg starts");
        let dir = std::env::temp_dir().join(format!("ks-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let broken = dir.join("broken.mp4");
        std::fs::write(&broken, b"this is not a video").expect("write");
        for path in [dir.join("missing.mp4"), broken] {
            let mut video = Video::open(&path, 0.0).expect("thread starts");
            let began = std::time::Instant::now();
            while !video.failed() && began.elapsed() < Duration::from_secs(5) {
                assert!(video.frame_at(0.5).is_none());
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(video.failed(), "{}", path.display());
            assert!(video.take_error().is_some());
            // Reported once only.
            assert!(video.take_error().is_none());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
