//! What the singing screen shows behind the notes. SPEC section 5,
//! "Background modes": Video, Picture (`#BACKGROUND`, else a blurred
//! cover) or Plain (the theme's colour).
//!
//! Video falls back to Picture when there is no video, it can't be played,
//! or it hasn't started yet (a negative video time). Picture falls back to
//! Plain. Unless Video is chosen the video file isn't opened at all.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use tracing::{info, warn};

use crate::gpu::backdrop::Backdrop;
use crate::media::picture::{self, Look, Picture};
use crate::media::video::{Video, VideoError};
use crate::strings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Video,
    Picture,
    Plain,
}

/// The song's files that can go behind the notes, already found on disk.
#[derive(Debug, Clone, Default)]
pub struct BackgroundFiles {
    pub video: Option<PathBuf>,
    pub background: Option<PathBuf>,
    pub cover: Option<PathBuf>,
}

enum PictureState {
    Loading(Receiver<anyhow::Result<Picture>>),
    Ready(Arc<Picture>),
    None,
}

pub struct Background {
    mode: Mode,
    files: BackgroundFiles,
    video: Option<Video>,
    /// Set when the video failed once: it isn't tried again for this song.
    video_unplayable: bool,
    picture: PictureState,
    /// A message for the screen to show, once.
    notice: Option<String>,
}

impl Background {
    /// Starts loading the picture and, in Video mode, opening the video at
    /// `video_s`. Both happen on worker threads.
    pub fn new(files: BackgroundFiles, mode: Mode, cover_blur: f32, video_s: f64) -> Background {
        let picture = match (&files.background, &files.cover) {
            (Some(path), _) => {
                PictureState::Loading(picture::load_in_background(path.clone(), Look::Sharp))
            }
            (None, Some(path)) => PictureState::Loading(picture::load_in_background(
                path.clone(),
                Look::Blurred(cover_blur),
            )),
            (None, None) => PictureState::None,
        };
        let mut background = Background {
            mode,
            files,
            video: None,
            video_unplayable: false,
            picture,
            notice: None,
        };
        background.open_video_if_needed(video_s);
        background
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The next mode that shows something different: modes without the
    /// files they need are skipped.
    pub fn cycle(&mut self, video_s: f64) {
        let has_video = self.files.video.is_some() && !self.video_unplayable;
        let has_picture = !matches!(self.picture, PictureState::None);
        let order = [Mode::Video, Mode::Picture, Mode::Plain];
        let at = order.iter().position(|&m| m == self.mode).unwrap_or(0);
        let next = (1..=order.len())
            .map(|step| order[(at + step) % order.len()])
            .find(|&mode| match mode {
                Mode::Video => has_video,
                Mode::Picture => has_picture,
                Mode::Plain => true,
            })
            .unwrap_or(Mode::Plain);
        self.set_mode(next, video_s);
    }

    pub fn set_mode(&mut self, mode: Mode, video_s: f64) {
        if mode == self.mode {
            return;
        }
        info!("background: {mode:?}");
        self.mode = mode;
        self.notice = Some(
            match mode {
                Mode::Video => strings::tr(strings::BACKGROUND_VIDEO),
                Mode::Picture => strings::tr(strings::BACKGROUND_PICTURE),
                Mode::Plain => strings::tr(strings::BACKGROUND_PLAIN),
            }
            .to_owned(),
        );
        if mode == Mode::Video {
            self.open_video_if_needed(video_s);
        } else {
            // SPEC section 5: not open unless Video is on.
            self.video = None;
        }
    }

    fn open_video_if_needed(&mut self, video_s: f64) {
        if self.mode != Mode::Video || self.video.is_some() || self.video_unplayable {
            return;
        }
        let Some(path) = &self.files.video else {
            return;
        };
        match Video::open(path, video_s.max(0.0)) {
            Ok(video) => self.video = Some(video),
            Err(error) => {
                warn!("{error:#}");
                self.video_unplayable = true;
            }
        }
    }

    /// What to draw at video time `video_s`. Call once per frame.
    pub fn backdrop_at(&mut self, video_s: f64) -> Option<Backdrop> {
        self.poll_picture();
        if let Some(video) = &mut self.video {
            let frame = video.frame_at(video_s);
            if let Some(error) = video.take_error() {
                self.notice = match &error {
                    VideoError::MissingCodec(codec) => Some(strings::missing_codec(codec)),
                    VideoError::NoVideo => None,
                    VideoError::Other(_) => Some(strings::tr(strings::VIDEO_BROKEN).to_owned()),
                };
                self.video_unplayable = true;
                self.video = None;
            } else if let Some(frame) = frame {
                return Some(Backdrop::Video(frame));
            }
        }
        match (&self.mode, &self.picture) {
            (Mode::Video | Mode::Picture, PictureState::Ready(picture)) => {
                Some(Backdrop::Picture(Arc::clone(picture)))
            }
            _ => None,
        }
    }

    fn poll_picture(&mut self) {
        let PictureState::Loading(receiver) = &self.picture else {
            return;
        };
        self.picture = match receiver.try_recv() {
            Ok(Ok(picture)) => PictureState::Ready(Arc::new(picture)),
            Ok(Err(error)) => {
                warn!("background picture: {error:#}");
                PictureState::None
            }
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => PictureState::None,
        };
    }

    /// True while something is on its way that will change the picture.
    pub fn is_loading(&self) -> bool {
        matches!(self.picture, PictureState::Loading(_))
            || self.video.as_ref().is_some_and(Video::waiting)
    }

    /// A message to show, if there is a new one.
    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
}
