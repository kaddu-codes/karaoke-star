//! Decoding and seeking with FFmpeg, checked against the generated test song.
//! Its clicks sit at known samples, so we can measure where audio lands.

use std::path::PathBuf;

use karaoke_star::media::audio::{AudioDecoder, OUTPUT_CHANNELS, OUTPUT_RATE};
use karaoke_star::song::{self, timing};
use karaoke_star::testsong;

struct TempFolder(PathBuf);

impl TempFolder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("karaoke-star-it-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp folder");
        TempFolder(path)
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes the test song's WAV and returns its path and the parsed song.
fn test_song(dir: &TempFolder) -> (PathBuf, song::Song) {
    let generated = testsong::generate(false);
    let path = dir.0.join("test.wav");
    std::fs::write(&path, testsong::wav_bytes(&generated.samples)).expect("write wav");
    let song = song::parse(generated.text.as_bytes()).expect("parses").song;
    (path, song)
}

/// How many frames after a note's start the click detector fires. The click
/// rises from zero, so it passes the threshold a few samples in. Measured on
/// the original samples, so decoded audio can be compared exactly.
fn detector_offset() -> usize {
    let generated = testsong::generate(false);
    let song = song::parse(generated.text.as_bytes()).expect("parses").song;
    let start = note_starts_s(&song)[0];
    let index = (start * f64::from(OUTPUT_RATE)).round() as usize;
    let found = generated.samples[index..]
        .iter()
        .position(|s| s.abs() > 0.3)
        .expect("click in source");
    assert!(found < 10);
    found
}

fn decode_all(decoder: &mut AudioDecoder) -> Vec<f32> {
    let mut out = Vec::new();
    while decoder.read(&mut out).expect("decodes") {}
    out
}

/// The first frame from `start` whose left sample is loud: a click.
fn first_click(samples: &[f32], start_frame: usize) -> Option<usize> {
    samples
        .as_chunks::<OUTPUT_CHANNELS>()
        .0
        .iter()
        .enumerate()
        .skip(start_frame)
        .find(|(_, frame)| frame[0].abs() > 0.3)
        .map(|(index, _)| index)
}

fn note_starts_s(song: &song::Song) -> Vec<f64> {
    song.voices[0]
        .lines
        .iter()
        .flat_map(|l| &l.notes)
        .map(|n| timing::beat_to_seconds(song, f64::from(n.start_beat)))
        .collect()
}

#[test]
fn decodes_whole_file_in_stereo_at_48k() {
    karaoke_star::media::init().expect("ffmpeg");
    let dir = TempFolder::new("whole");
    let (path, song) = test_song(&dir);
    let mut decoder = AudioDecoder::open(&path).expect("opens");
    let samples = decode_all(&mut decoder);
    let expected_frames = testsong::generate(false).samples.len();
    assert_eq!(samples.len(), expected_frames * OUTPUT_CHANNELS);

    // Every click is where the file says the note starts, to the sample.
    let offset = detector_offset();
    for start in note_starts_s(&song) {
        let expected = (start * f64::from(OUTPUT_RATE)).round() as usize + offset;
        let found = first_click(&samples, expected - 5).expect("click");
        assert_eq!(found, expected);
    }

    // Mono comes out at full level on both channels.
    let source = testsong::generate(false).samples;
    let peak = |s: &[f32]| s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let right: Vec<f32> = samples.iter().skip(1).step_by(2).copied().collect();
    assert!((peak(&left) - peak(&source)).abs() < 0.001);
    assert_eq!(left, right);
}

#[test]
fn seeking_lands_on_the_exact_sample() {
    karaoke_star::media::init().expect("ffmpeg");
    let dir = TempFolder::new("seek");
    let (path, song) = test_song(&dir);
    let mut decoder = AudioDecoder::open(&path).expect("opens");

    // Seek to 100 ms before some notes; the click must come 4800 frames in.
    let expected = 4800 + detector_offset();
    for start in note_starts_s(&song).into_iter().step_by(7) {
        decoder.seek(start - 0.1).expect("seeks");
        let mut samples = Vec::new();
        while samples.len() < 9600 * OUTPUT_CHANNELS && decoder.read(&mut samples).expect("decodes")
        {
        }
        let found = first_click(&samples, 0).expect("click after seek");
        assert_eq!(found, expected, "seek to {start:.3}");
    }
}

#[test]
fn seeking_backwards_after_the_end_works() {
    karaoke_star::media::init().expect("ffmpeg");
    let dir = TempFolder::new("rewind");
    let (path, _) = test_song(&dir);
    let mut decoder = AudioDecoder::open(&path).expect("opens");
    let whole = decode_all(&mut decoder);
    decoder.seek(0.0).expect("seeks");
    let again = decode_all(&mut decoder);
    assert_eq!(whole.len(), again.len());
}

#[test]
fn resamples_44100_to_48000() {
    karaoke_star::media::init().expect("ffmpeg");
    let dir = TempFolder::new("rate");
    // Write 2 s of 44.1 kHz silence with a click at exactly 1 s.
    let mut samples = vec![0.0f32; 88_200];
    samples[44_100] = 0.9;
    samples[44_101] = 0.9;
    let mut wav = testsong::wav_bytes(&samples);
    wav[24..28].copy_from_slice(&44_100u32.to_le_bytes());
    wav[28..32].copy_from_slice(&88_200u32.to_le_bytes());
    let path = dir.0.join("44k.wav");
    std::fs::write(&path, wav).expect("write");

    let mut decoder = AudioDecoder::open(&path).expect("opens");
    let out = decode_all(&mut decoder);
    let frames = out.len() / OUTPUT_CHANNELS;
    assert!(frames.abs_diff(96_000) <= 64, "{frames} frames");
    let click = out
        .as_chunks::<OUTPUT_CHANNELS>()
        .0
        .iter()
        .position(|f| f[0].abs() > 0.2)
        .expect("click");
    // The resampler's filter delay is a few samples at most.
    assert!(click.abs_diff(48_000) <= 32, "click at {click}");
}

#[test]
fn missing_and_broken_files_are_errors_not_crashes() {
    karaoke_star::media::init().expect("ffmpeg");
    let dir = TempFolder::new("broken");
    assert!(AudioDecoder::open(&dir.0.join("nothing.mp3")).is_err());
    let junk = dir.0.join("junk.mp3");
    std::fs::write(&junk, b"this is not audio at all").expect("write");
    assert!(AudioDecoder::open(&junk).is_err());

    // A file cut off in the middle plays what is there.
    let (path, _) = test_song(&dir);
    let bytes = std::fs::read(&path).expect("read");
    let cut = dir.0.join("cut.wav");
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).expect("write");
    let mut decoder = AudioDecoder::open(&cut).expect("opens");
    assert!(!decode_all(&mut decoder).is_empty());
}

/// Seeking in a real file, for example an MP3 from the owner's library:
/// `KARAOKE_AUDIO=/path/to/song.mp3 cargo test --release -- --ignored`
/// Compares audio after a seek with the same moment in a full decode, and
/// reports how many frames apart they are (0 is perfect).
#[test]
#[ignore = "needs KARAOKE_AUDIO pointing at a real audio file"]
fn seeking_in_a_real_file() {
    let Ok(path) = std::env::var("KARAOKE_AUDIO") else {
        panic!("set KARAOKE_AUDIO to an audio file");
    };
    karaoke_star::media::init().expect("ffmpeg");
    let mut decoder = AudioDecoder::open(std::path::Path::new(&path)).expect("opens");
    let whole = decode_all(&mut decoder);
    let total_s = whole.len() as f64 / OUTPUT_CHANNELS as f64 / f64::from(OUTPUT_RATE);
    println!(
        "{path}: {total_s:.3} s decoded, header says {:?}",
        decoder.duration_s()
    );

    let window = 4800; // compare 0.1 s
    for target in [total_s * 0.25, total_s * 0.5, total_s * 0.75] {
        decoder.seek(target).expect("seeks");
        let mut after = Vec::new();
        while after.len() < (window + 9600) * OUTPUT_CHANNELS
            && decoder.read(&mut after).expect("decodes")
        {}
        // Skip 50 ms: some decoders need a frame to settle after a seek.
        let skip = 2400;
        let probe = &after[skip * OUTPUT_CHANNELS..(skip + window) * OUTPUT_CHANNELS];
        let expected = (target * f64::from(OUTPUT_RATE)).round() as usize + skip;
        let mut best = (f64::MAX, 0i64);
        for shift in -2000i64..=2000 {
            let start = (expected as i64 + shift) as usize * OUTPUT_CHANNELS;
            let reference = &whole[start..start + window * OUTPUT_CHANNELS];
            let error: f64 = probe
                .iter()
                .zip(reference)
                .map(|(a, b)| f64::from(a - b).powi(2))
                .sum();
            if error < best.0 {
                best = (error, shift);
            }
        }
        println!(
            "seek to {target:7.3} s: off by {} frames ({:.2} ms), residual {:.2e}",
            best.1,
            best.1 as f64 / 48.0,
            best.0
        );
        assert!(best.1.abs() <= 48, "more than 1 ms off");
    }
}
