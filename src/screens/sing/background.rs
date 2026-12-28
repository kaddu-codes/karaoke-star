//! What the singing screen shows behind the notes. SPEC section 5,
//! "Background modes": Video, Visualiser, Picture (`#BACKGROUND`, else a
//! blurred cover) or Plain (the theme's colour).
//!
//! Video falls back to the visualiser when there is no video or it can't be
//! played, or to Picture if nothing is to move (sparkles off). Until a video
//! starts (a negative video time) Picture shows. Picture falls back to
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
    Visualiser,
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
    /// The visualiser may stand in for a video (sparkles aren't off).
    moving: bool,
    picture: PictureState,
    /// A message for the screen to show, once.
    notice: Option<String>,
}

impl Background {
    /// Starts loading the picture and, in Video mode, opening the video at
    /// `video_s`. Both happen on worker threads.
    /// `moving`: see `set_moving`.
    pub fn new(
        files: BackgroundFiles,
        mode: Mode,
        moving: bool,
        cover_blur: f32,
        video_s: f64,
    ) -> Background {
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
            moving,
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
        let has_picture = !matches!(self.picture, PictureState::None);
        let next = next_mode(self.mode, self.has_video(), has_picture, self.moving);
        self.set_mode(next, video_s);
    }

    fn has_video(&self) -> bool {
        self.files.video.is_some() && !self.video_unplayable
    }

    /// Whether the visualiser may stand in for a missing video. Chosen
    /// itself, it always shows.
    pub fn set_moving(&mut self, moving: bool) {
        self.moving = moving;
    }

    /// The visualiser is what shows now.
    pub fn is_visualiser(&self) -> bool {
        shows_visualiser(self.mode, self.has_video(), self.moving)
    }

    pub fn set_mode(&mut self, mode: Mode, video_s: f64) {
        if mode == self.mode {
            return;
        }
        info!("background: {mode:?}");
        self.mode = mode;
        self.notice = Some(
            match mode {
                _ if self.is_visualiser() => strings::tr(strings::BACKGROUND_VISUALISER),
                Mode::Video => strings::tr(strings::BACKGROUND_VIDEO),
                Mode::Visualiser => strings::tr(strings::BACKGROUND_VISUALISER),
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

    /// What to draw at video time `video_s`, unless it is the visualiser
    /// (`is_visualiser`). Call once per frame.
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

fn shows_visualiser(mode: Mode, has_video: bool, moving: bool) -> bool {
    match mode {
        Mode::Visualiser => true,
        Mode::Video => !has_video && moving,
        Mode::Picture | Mode::Plain => false,
    }
}

/// The mode after `mode` that shows something else. Without a video, Video
/// shows the visualiser: then that is the one offered, not both, so the
/// choice still brings videos back in the next song.
fn next_mode(mode: Mode, has_video: bool, has_picture: bool, moving: bool) -> Mode {
    let order = [Mode::Video, Mode::Visualiser, Mode::Picture, Mode::Plain];
    let stands_in = !has_video && moving;
    let at = order.iter().position(|&m| m == mode).unwrap_or(0);
    (1..=order.len())
        .map(|step| order[(at + step) % order.len()])
        .find(|&next| match next {
            Mode::Video => has_video || (stands_in && mode != Mode::Visualiser),
            Mode::Visualiser => !stands_in,
            Mode::Picture => has_picture,
            Mode::Plain => true,
        })
        .unwrap_or(Mode::Plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The modes `V` goes through from `mode`, until it is back.
    fn round(mode: Mode, has_video: bool, has_picture: bool, moving: bool) -> Vec<Mode> {
        let mut out = vec![mode];
        loop {
            let next = next_mode(out[out.len() - 1], has_video, has_picture, moving);
            if out.contains(&next) {
                return out;
            }
            out.push(next);
        }
    }

    #[test]
    fn a_song_without_a_video_shows_the_visualiser() {
        assert!(shows_visualiser(Mode::Video, false, true));
        assert!(!shows_visualiser(Mode::Video, true, true));
        // Sparkles off: nothing moves by itself, but it can be chosen.
        assert!(!shows_visualiser(Mode::Video, false, false));
        assert!(shows_visualiser(Mode::Visualiser, true, false));
        assert!(!shows_visualiser(Mode::Picture, false, true));
    }

    #[test]
    fn cycling_shows_something_new_each_time() {
        use Mode::{Picture, Plain, Video, Visualiser};
        let all = [Video, Visualiser, Picture, Plain];
        assert_eq!(round(Video, true, true, true), all);
        assert_eq!(round(Video, false, true, true), [Video, Picture, Plain]);
        assert_eq!(round(Video, false, false, true), [Video, Plain]);
        assert_eq!(
            round(Visualiser, false, true, true),
            [Visualiser, Picture, Plain, Video]
        );
        assert_eq!(
            round(Visualiser, false, true, false),
            [Visualiser, Picture, Plain]
        );
    }
}
