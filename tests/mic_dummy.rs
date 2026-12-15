//! The whole microphone path, run on SDL's silent "dummy" audio driver: it
//! delivers silence in real time like a sound card. This checks that a mic
//! opens, the callback and worker run, results come every 10 ms, are timed
//! close to now, and say "no voice". What it can't check is a real mic:
//! that needs someone singing.
//!
//! One test function, because SDL may be started only once per process.

use std::time::{Duration, Instant};

use karaoke_star::audio::mic::{self, Heard, Mic};

#[test]
fn a_silent_mic_on_the_dummy_driver() {
    sdl3::hint::set("SDL_AUDIO_DRIVER", "dummy");
    let sdl = sdl3::init().expect("SDL starts");
    let audio = sdl.audio().expect("SDL audio starts");
    assert_eq!(audio.current_audio_driver(), "dummy");

    let found = mic::list(&audio);
    let Some(info) = found.first() else {
        panic!("the dummy driver offers no recording device");
    };
    let origin = Instant::now();
    let mut mic = Mic::open(&audio, info, origin).expect("opens");

    let mut heard: Vec<Heard> = Vec::new();
    std::thread::sleep(Duration::from_millis(1500));
    mic.take(&mut heard);
    let now_s = origin.elapsed().as_secs_f64();

    // About 100 results a second once the first window is full (43 ms) and
    // the median has started (40 ms more).
    assert!(heard.len() > 80, "only {} results", heard.len());
    assert!(
        heard.iter().all(|h| h.midi.is_none()),
        "silence had a pitch"
    );
    for pair in heard.windows(2) {
        let step = pair[1].at_s - pair[0].at_s;
        assert!((step - 0.010).abs() < 0.002, "results {step:.4} s apart");
    }
    // The newest result describes the middle of a window that ended a few
    // milliseconds ago, plus the median's two steps.
    let last = heard.last().map_or(0.0, |h| h.at_s);
    let age = now_s - last;
    assert!((0.0..0.2).contains(&age), "newest result is {age:.3} s old");

    // Dropping it stops the worker without hanging.
    let began = Instant::now();
    drop(mic);
    assert!(began.elapsed() < Duration::from_millis(200));
}
