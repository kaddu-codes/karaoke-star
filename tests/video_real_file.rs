//! Plays a real song video through `Video` the way the singing screen does,
//! with a simulated clock, and measures how far the shown frame lags.
//! SPEC section 12: video within 60 ms of the audio.
//!
//! Needs a video file, so it is ignored by default:
//!
//! ```text
//! KS_TEST_VIDEO="/path/to/song.mp4" cargo test --release --test video_real_file -- --ignored --nocapture
//! ```

use std::path::PathBuf;
use std::time::{Duration, Instant};

use karaoke_star::media::video::Video;

const BUDGET_S: f64 = 0.060;

fn video_path() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("KS_TEST_VIDEO")?);
    path.exists().then_some(path)
}

/// Shows frames for `seconds` of clock time from `start_s`, at about 60
/// frames per second. Returns how long until the right frame was on
/// screen, and the worst lag after that.
fn play(video: &mut Video, start_s: f64, seconds: f64) -> (f64, f64) {
    let began = Instant::now();
    let mut worst: f64 = 0.0;
    let mut settled: Option<f64> = None;
    loop {
        let elapsed = began.elapsed().as_secs_f64();
        if elapsed > seconds {
            break;
        }
        let t = start_s + elapsed;
        if let Some(frame) = video.frame_at(t) {
            // A frame is on screen until the next one: its time can be up
            // to one frame before `t` and still be the right one.
            let lag = t - frame.time_s;
            if settled.is_none() && (0.0..BUDGET_S).contains(&lag) {
                settled = Some(elapsed);
            }
            if settled.is_some() {
                worst = worst.max(lag.abs());
            }
        }
        assert!(
            !video.failed(),
            "the video failed: {:?}",
            video.take_error()
        );
        std::thread::sleep(Duration::from_micros(16_600));
    }
    (settled.unwrap_or(f64::INFINITY), worst)
}

#[test]
#[ignore = "needs KS_TEST_VIDEO pointing to a real video"]
fn a_real_video_keeps_up_seeks_and_rewinds() {
    let Some(path) = video_path() else {
        panic!("set KS_TEST_VIDEO to a video file");
    };
    karaoke_star::media::init().expect("FFmpeg starts");
    let mut video = Video::open(&path, 20.0).expect("thread starts");

    // Opening, resume after pause (3 s back), and a jump forward as Right
    // does.
    for (what, start_s) in [
        ("open at 20 s", 20.0),
        ("rewind to 21 s", 21.0),
        ("jump to 60 s", 60.0),
    ] {
        let (settled, lag) = play(&mut video, start_s, 3.0);
        println!(
            "{what}: right frame after {:.0} ms, then worst lag {:.0} ms",
            settled * 1000.0,
            lag * 1000.0
        );
        assert!(settled < 0.5, "{what}: took {settled:.3} s");
        // One frame at 25 fps is 40 ms; the budget allows a little more.
        assert!(lag < BUDGET_S, "{what}: lag {:.0} ms", lag * 1000.0);
    }
}
