//! The clock against the real sound output, in silence: the test song starts
//! with 2 s of silence and the volumes are set to 0 at once, so nothing is
//! heard. A real sound card keeps time with its own crystal, so this shows
//! whether the clock follows the device and how steady it is.
//!
//! `cargo test --release --test playback_real_device -- --ignored --nocapture`

use std::time::{Duration, Instant};

use karaoke_star::audio::{Playback, Role, TrackFile};
use karaoke_star::testsong;

#[test]
#[ignore = "uses the real sound output (silently)"]
fn clock_on_the_real_device() {
    let dir = std::env::temp_dir().join(format!("karaoke-star-real-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let wav = dir.join("test.wav");
    std::fs::write(
        &wav,
        testsong::wav_bytes(&testsong::generate(false).samples),
    )
    .expect("wav");

    karaoke_star::media::init().expect("ffmpeg");
    let sdl = sdl3::init().expect("sdl");
    let audio = sdl.audio().expect("sdl audio");
    println!("audio driver: {}", audio.current_audio_driver());

    let tracks = [TrackFile {
        path: wav,
        role: Role::Music,
    }];
    let mut playback = Playback::start(&audio, &tracks, 0.0, None).expect("starts");
    playback.set_volume(Role::Music, 0.0);
    playback.set_volume(Role::Vocals, 0.0);
    println!(
        "estimated output latency: {:.1} ms",
        playback.latency_s() * 1000.0
    );

    std::thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    let first = playback.position_s();
    let mut previous = first;
    let mut backwards: f64 = 0.0;
    let mut worst_jitter: f64 = 0.0;
    // Read at 60 frames a second for 5 s, like the game would.
    while started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_micros(16_667));
        let position = playback.position_s();
        let expected = first + started.elapsed().as_secs_f64();
        backwards = backwards.max(previous - position);
        worst_jitter = worst_jitter.max((position - expected).abs());
        previous = position;
    }
    let drift = (previous - first) - started.elapsed().as_secs_f64();
    println!(
        "5 s: drift {:+.2} ms, largest distance from the wall clock {:.2} ms, \
         worst step back {:.3} ms, underruns {}",
        drift * 1000.0,
        worst_jitter * 1000.0,
        backwards * 1000.0,
        playback.underruns()
    );
    assert_eq!(backwards, 0.0);
    assert!(drift.abs() < 0.01, "drift {drift}");
    assert_eq!(playback.underruns(), 0);
    drop(playback);
    let _ = std::fs::remove_dir_all(&dir);
}
