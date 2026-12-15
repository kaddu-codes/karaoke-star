//! When the video must seek to stay with the audio. SPEC section 5: late
//! frames are dropped, and more than 0.5 s behind means seek.
//!
//! Pure: times in, a decision out. `Video::frame_at` feeds it.

/// More than this far behind the audio: give up catching up and seek.
pub const MAX_BEHIND_S: f64 = 0.5;
/// The audio went back further than this (a rewind on resume, a seek):
/// the frames we have are from the future, so seek.
pub const MAX_BACK_S: f64 = 0.1;
/// Seeking takes the decoder a moment. When it fell behind, aim this far
/// ahead so the first new frame isn't already late.
pub const BEHIND_LEAD_S: f64 = 0.25;
/// While a seek is under way, only a jump this big asks for another one.
pub const NEW_JUMP_S: f64 = 2.0;

/// What `Video` knows when it decides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Situation {
    /// Where the video should be now.
    pub wanted_s: f64,
    /// The frame on screen, if any.
    pub shown_s: Option<f64>,
    /// The next frame, already decoded, if any. It is later than `wanted_s`,
    /// or it would be on screen.
    pub next_s: Option<f64>,
    /// The target of a seek whose first frame hasn't arrived yet.
    pub seeking_to: Option<f64>,
    /// The decoder reached the end of the file.
    pub ended: bool,
}

/// Where to seek to, or `None` to carry on.
pub fn seek_target(s: Situation) -> Option<f64> {
    if let Some(target) = s.seeking_to {
        // Wait for the seek, unless the audio has jumped somewhere else.
        return ((s.wanted_s - target).abs() > NEW_JUMP_S).then_some(s.wanted_s);
    }
    // Nothing shown yet: the first frames are on their way.
    let shown = s.shown_s?;
    if s.wanted_s < shown - MAX_BACK_S {
        return Some(s.wanted_s);
    }
    let starved = s.next_s.is_none() && !s.ended;
    let behind = s.wanted_s - shown;
    if starved && behind > NEW_JUMP_S {
        // The audio jumped ahead: land exactly there.
        return Some(s.wanted_s);
    }
    if starved && behind > MAX_BEHIND_S {
        // The decoder fell behind: give it a head start.
        return Some(s.wanted_s + BEHIND_LEAD_S);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(wanted_s: f64, shown_s: f64, next_s: Option<f64>) -> Situation {
        Situation {
            wanted_s,
            shown_s: Some(shown_s),
            next_s,
            seeking_to: None,
            ended: false,
        }
    }

    #[test]
    fn steady_playback_never_seeks() {
        assert_eq!(seek_target(playing(10.02, 10.0, Some(10.04))), None);
        // A frame or two late while the decoder catches up is fine.
        assert_eq!(seek_target(playing(10.3, 10.0, None)), None);
    }

    #[test]
    fn far_behind_seeks_a_little_ahead() {
        let target = seek_target(playing(10.6, 10.0, None)).expect("seeks");
        assert!((target - (10.6 + BEHIND_LEAD_S)).abs() < 1e-9);
    }

    #[test]
    fn a_jump_ahead_lands_exactly() {
        assert_eq!(seek_target(playing(60.0, 24.0, None)), Some(60.0));
    }

    #[test]
    fn behind_but_frames_waiting_is_not_starved() {
        // The next frame is queued: it will be shown, no need to seek.
        assert_eq!(seek_target(playing(10.6, 10.0, Some(10.7))), None);
    }

    #[test]
    fn going_back_seeks_exactly() {
        // Resume rewinds 3 s.
        assert_eq!(seek_target(playing(7.0, 10.0, Some(10.04))), Some(7.0));
        // Tiny steps back from smoothing are not a rewind.
        assert_eq!(seek_target(playing(9.95, 10.0, Some(10.04))), None);
    }

    #[test]
    fn waits_for_a_seek_unless_the_audio_jumps_again() {
        let mut s = playing(30.0, 10.0, None);
        s.seeking_to = Some(29.8);
        assert_eq!(seek_target(s), None);
        s.wanted_s = 40.0;
        assert_eq!(seek_target(s), Some(40.0));
    }

    #[test]
    fn the_end_holds_the_last_frame() {
        let mut s = playing(200.0, 180.0, None);
        s.ended = true;
        assert_eq!(seek_target(s), None);
    }

    #[test]
    fn nothing_shown_yet_waits() {
        let s = Situation {
            wanted_s: 5.0,
            shown_s: None,
            next_s: None,
            seeking_to: None,
            ended: false,
        };
        assert_eq!(seek_target(s), None);
    }
}
