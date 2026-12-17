//! The whole playback path, run on SDL's silent "dummy" audio driver: it
//! consumes samples in real time like a sound card, but plays nothing. This
//! checks the clock, pause, seek and the end of a song without speakers.
//! What it can't check is the real device's latency: that needs ears.
//!
//! One test function, because SDL may be started only once per process.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use karaoke_star::audio::{Playback, Role, TrackFile};
use karaoke_star::testsong;

fn wait(playback: &mut Playback, duration: Duration) -> f64 {
    let until = Instant::now() + duration;
    let mut position = playback.position_s();
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
        position = playback.position_s();
    }
    position
}

/// Reads the clock every 5 ms for `duration`; returns the largest step
/// backwards and how far the position moved compared with the wall clock.
fn watch(playback: &mut Playback, duration: Duration) -> (f64, f64) {
    let started = Instant::now();
    let first = playback.position_s();
    let mut previous = first;
    let mut worst_backwards: f64 = 0.0;
    while started.elapsed() < duration {
        std::thread::sleep(Duration::from_millis(5));
        let now = playback.position_s();
        worst_backwards = worst_backwards.max(previous - now);
        previous = now;
    }
    let drift = (previous - first) - started.elapsed().as_secs_f64();
    (worst_backwards, drift)
}

/// How far the clock may move differently from the wall clock. The clock
/// follows the device, as it must (rule 1), and the dummy driver keeps time by
/// sleeping, which runs 1 to 5 % slow. A real sound card keeps far better
/// time: `tests/playback_real_device.rs` measures that.
const DUMMY_DRIVER_DRIFT_S: f64 = 0.1;

fn write_test_song(dir: &Path) -> PathBuf {
    let song = testsong::generate(false);
    let path = dir.join("test.wav");
    std::fs::write(&path, testsong::wav_bytes(&song.samples)).expect("write wav");
    path
}

#[test]
fn playback_on_the_dummy_driver() {
    let dir = std::env::temp_dir().join(format!("karaoke-star-play-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let wav = write_test_song(&dir);

    karaoke_star::media::init().expect("ffmpeg");
    sdl3::hint::set("SDL_AUDIO_DRIVER", "dummy");
    let sdl = sdl3::init().expect("sdl");
    let audio = sdl.audio().expect("sdl audio");
    assert_eq!(audio.current_audio_driver(), "dummy");

    let tracks = [TrackFile {
        path: wav.clone(),
        role: Role::Music,
    }];

    // Plays in real time, never backwards.
    let mut playback = Playback::start(&audio, &tracks, 0.0, None).expect("starts");
    wait(&mut playback, Duration::from_millis(300));
    let (backwards, drift) = watch(&mut playback, Duration::from_secs(2));
    println!(
        "2 s of play: drift {:+.1} ms, worst step back {:.3} ms",
        drift * 1000.0,
        backwards * 1000.0
    );
    assert_eq!(backwards, 0.0, "the clock went backwards");
    assert!(drift.abs() < DUMMY_DRIVER_DRIFT_S, "drift {drift}");
    assert_eq!(playback.underruns(), 0);

    // Pause holds the position.
    playback.set_paused(true);
    let paused_at = wait(&mut playback, Duration::from_millis(100));
    let still = wait(&mut playback, Duration::from_millis(500));
    println!("paused at {paused_at:.3} s, 0.5 s later {still:.3} s");
    assert_eq!(paused_at, still);

    // Resume carries on from there.
    playback.set_paused(false);
    let resumed = wait(&mut playback, Duration::from_millis(500));
    assert!(
        resumed > still + 0.4 && resumed < still + 0.6,
        "resumed at {resumed}"
    );

    // Seek forwards and backwards; the position follows within 100 ms.
    for target in [20.0, 5.0, 0.0] {
        playback.seek(target);
        let landed = wait(&mut playback, Duration::from_millis(100));
        println!("seek to {target:.1} s: 0.1 s later at {landed:.3} s");
        assert!(
            landed >= target && landed < target + 0.15,
            "seek to {target}: {landed}"
        );
    }
    let (backwards, drift) = watch(&mut playback, Duration::from_secs(1));
    assert_eq!(backwards, 0.0);
    assert!(drift.abs() < DUMMY_DRIVER_DRIFT_S);
    assert_eq!(playback.underruns(), 0);
    drop(playback);

    // #START and #END: start at 25 s, stop at 26 s.
    let mut playback = Playback::start(&audio, &tracks, 25.0, Some(26.0)).expect("starts");
    let at_start = wait(&mut playback, Duration::from_millis(50));
    // Just after the start, the sound of 25.0 s is still in the device's
    // buffer, so the clock may read a little less: that is correct.
    assert!((24.95..25.2).contains(&at_start), "started at {at_start}");
    wait(&mut playback, Duration::from_millis(1300));
    assert!(playback.is_finished(), "should have stopped at #END");
    let at_end = playback.position_s();
    println!("#END: stopped at {at_end:.3} s");
    assert!((at_end - 26.0).abs() < 0.03, "stopped at {at_end}");

    // Seeking back after the end plays again.
    playback.seek(25.5);
    wait(&mut playback, Duration::from_millis(200));
    assert!(!playback.is_finished());
    drop(playback);

    // A lead-in: a second of silence, the clock running from -1 s into the
    // music without a step back, and seeking into the silence again.
    let mut playback = Playback::start_on(&audio, &tracks, (0.0, None), 1.0, Instant::now(), None)
        .expect("starts");
    let at_start = wait(&mut playback, Duration::from_millis(50));
    println!("lead-in: started at {at_start:.3} s");
    assert!((-1.05..-0.8).contains(&at_start), "started at {at_start}");
    let (backwards, drift) = watch(&mut playback, Duration::from_millis(1500));
    let after = playback.position_s();
    println!(
        "lead-in: at {after:.3} s after 1.5 s, drift {:+.1} ms",
        drift * 1000.0
    );
    assert_eq!(backwards, 0.0, "the clock went backwards");
    assert!(drift.abs() < DUMMY_DRIVER_DRIFT_S, "drift {drift}");
    assert!(after > 0.4, "into the music at {after}");
    assert_eq!(playback.underruns(), 0);
    playback.seek(-0.5);
    let landed = wait(&mut playback, Duration::from_millis(100));
    assert!(
        (-0.5..-0.35).contains(&landed),
        "seek into the lead-in: {landed}"
    );
    // Below the lead-in it stops at its start.
    playback.seek(-5.0);
    let landed = wait(&mut playback, Duration::from_millis(100));
    assert!(
        (-1.0..-0.85).contains(&landed),
        "seek before the lead-in: {landed}"
    );
    drop(playback);

    // With #START, the silence comes before the start, not earlier music.
    let mut playback = Playback::start_on(
        &audio,
        &tracks,
        (25.0, Some(27.0)),
        1.0,
        Instant::now(),
        None,
    )
    .expect("starts");
    let at_start = wait(&mut playback, Duration::from_millis(50));
    assert!((23.95..24.2).contains(&at_start), "started at {at_start}");
    wait(&mut playback, Duration::from_millis(3300));
    assert!(playback.is_finished(), "should have stopped at #END");
    let at_end = playback.position_s();
    assert!((at_end - 27.0).abs() < 0.03, "stopped at {at_end}");
    drop(playback);

    // A missing file: no crash, the song just ends.
    let missing = [TrackFile {
        path: dir.join("missing.mp3"),
        role: Role::Music,
    }];
    let mut playback = Playback::start(&audio, &missing, 0.0, None).expect("starts");
    wait(&mut playback, Duration::from_millis(200));
    assert!(playback.is_finished());

    // Two tracks in step: the mix of two copies with vocals muted.
    let two = [
        TrackFile {
            path: wav.clone(),
            role: Role::Music,
        },
        TrackFile {
            path: wav,
            role: Role::Vocals,
        },
    ];
    let mut playback = Playback::start(&audio, &two, 0.0, None).expect("starts");
    playback.set_volume(Role::Vocals, 0.0);
    // Opening both files takes a moment; the clock waits at 0 meanwhile.
    wait(&mut playback, Duration::from_millis(300));
    let (_, drift) = watch(&mut playback, Duration::from_secs(1));
    println!(
        "two tracks: drift {:+.1} ms, underruns {}",
        drift * 1000.0,
        playback.underruns()
    );
    assert!(drift.abs() < DUMMY_DRIVER_DRIFT_S);
    assert_eq!(playback.underruns(), 0);
    drop(playback);

    let _ = std::fs::remove_dir_all(&dir);
}
