//! A generated test song: SPEC section 13, "Test song". We make it instead of
//! downloading one, so it has no copyright and its timing is exact.
//!
//! The audio is a sine tone at each note's pitch, with a sharp click where
//! each note starts. Played next to the notes on screen, any drift is easy to
//! hear and see. The lyrics are the note numbers. A duet version alternates
//! lines between the two voices and ends with a line they sing together.
//! Video is tested with real songs instead, see `tests/video_real_file.rs`.

use std::f64::consts::TAU;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

pub const RATE: u32 = 48_000;
/// The file's BPM: 0.05 s per beat.
pub const BPM: f64 = 300.0;
pub const GAP_MS: u32 = 2000;

const LINES: usize = 12;
const NOTES_PER_LINE: usize = 4;
/// A note starts every 8 beats (0.4 s) and lasts 6 (0.3 s).
const NOTE_SPACING: i32 = 8;
const NOTE_LENGTH: i32 = 6;
/// A line is 4 notes plus a rest: 40 beats, 2 s.
const LINE_SPACING: i32 = 40;
/// Silence after the last note.
const TAIL_S: f64 = 2.0;

/// A walk up and down a major scale, in semitones from C4.
const MELODY: [i32; 14] = [0, 2, 4, 5, 7, 9, 11, 12, 11, 9, 7, 5, 4, 2];

pub struct TestSong {
    /// The UltraStar file.
    pub text: String,
    /// Mono samples at `RATE`.
    pub samples: Vec<f32>,
}

struct GeneratedNote {
    voice: u8,
    kind: char,
    start_beat: i32,
    pitch: i32,
    text: String,
}

/// The notes of the song. Line 4 has a golden note, line 7 a freestyle note
/// and line 10 a rap note. In the duet, odd lines go to P2, an octave lower,
/// and both voices sing the last line.
fn notes(duet: bool) -> Vec<GeneratedNote> {
    let mut notes = Vec::new();
    let mut number = 1;
    for line in 0..LINES {
        let both = duet && line == LINES - 1;
        let voices: &[u8] = match (duet, both, line % 2) {
            (false, _, _) => &[1],
            (true, true, _) => &[1, 2],
            (true, false, 0) => &[1],
            (true, false, _) => &[2],
        };
        for k in 0..NOTES_PER_LINE {
            let start_beat = line as i32 * LINE_SPACING + k as i32 * NOTE_SPACING;
            let melody = MELODY[(line * NOTES_PER_LINE + k) % MELODY.len()];
            let kind = match (line, k) {
                (3, 3) => '*',
                (6, 2) => 'F',
                (9, 1) => 'R',
                _ => ':',
            };
            let last_in_line = k == NOTES_PER_LINE - 1;
            let text = if last_in_line {
                number.to_string()
            } else {
                format!("{number} ")
            };
            for &voice in voices {
                let pitch = if voice == 2 { melody - 12 } else { melody };
                notes.push(GeneratedNote {
                    voice,
                    kind,
                    start_beat,
                    pitch,
                    text: text.clone(),
                });
            }
            number += 1;
        }
    }
    notes
}

fn beat_to_seconds(beat: i32) -> f64 {
    f64::from(GAP_MS) / 1000.0 + f64::from(beat) * 15.0 / BPM
}

/// Hz for a pitch in semitones from C4 (A4 = 440 Hz is pitch 9).
pub fn frequency(pitch: i32) -> f64 {
    440.0 * 2f64.powf(f64::from(pitch - 9) / 12.0)
}

pub fn generate(duet: bool) -> TestSong {
    let notes = notes(duet);

    // The UltraStar file.
    let mut text = String::new();
    let title = if duet { "Test Duet" } else { "Test Song" };
    let _ = writeln!(text, "#TITLE:{title}");
    let _ = writeln!(text, "#ARTIST:Karaoke Star");
    let _ = writeln!(text, "#MP3:{}", audio_file_name(duet));
    let _ = writeln!(text, "#BPM:{BPM}");
    let _ = writeln!(text, "#GAP:{GAP_MS}");
    let _ = writeln!(text, "#LANGUAGE:English");
    let _ = writeln!(text, "#GENRE:Test");
    let _ = writeln!(text, "#YEAR:2026");
    let _ = writeln!(text, "#CREATOR:Karaoke Star");
    if duet {
        let _ = writeln!(text, "#P1:Voice 1");
        let _ = writeln!(text, "#P2:Voice 2");
    }
    let voices: &[u8] = if duet { &[1, 2] } else { &[1] };
    for &voice in voices {
        if duet {
            let _ = writeln!(text, "P{voice}");
        }
        let mine: Vec<&GeneratedNote> = notes.iter().filter(|n| n.voice == voice).collect();
        for (index, note) in mine.iter().enumerate() {
            // A line break before a note that starts a new line.
            if index > 0 && note.start_beat % LINE_SPACING == 0 {
                let previous_end = mine[index - 1].start_beat + NOTE_LENGTH;
                let _ = writeln!(text, "- {}", previous_end + 2);
            }
            let _ = writeln!(
                text,
                "{} {} {} {} {}",
                note.kind, note.start_beat, NOTE_LENGTH, note.pitch, note.text
            );
        }
    }
    text.push_str("E\n");

    // The audio.
    let last_beat = notes
        .iter()
        .map(|n| n.start_beat + NOTE_LENGTH)
        .max()
        .unwrap_or(0);
    let length_s = beat_to_seconds(last_beat) + TAIL_S;
    let mut samples = vec![0.0f32; (length_s * f64::from(RATE)) as usize];
    for note in &notes {
        let start = (beat_to_seconds(note.start_beat) * f64::from(RATE)).round() as usize;
        let length = (f64::from(NOTE_LENGTH) * 15.0 / BPM * f64::from(RATE)) as usize;
        add_tone(&mut samples[start..start + length], frequency(note.pitch));
        add_click(&mut samples[start..]);
    }
    for sample in &mut samples {
        *sample = sample.clamp(-1.0, 1.0);
    }

    TestSong { text, samples }
}

/// A sine tone with 5 ms fades, so it doesn't click by itself.
fn add_tone(out: &mut [f32], hz: f64) {
    let fade = (0.005 * f64::from(RATE)) as usize;
    let len = out.len();
    for (i, sample) in out.iter_mut().enumerate() {
        let envelope = (i.min(len - 1 - i) as f64 / fade as f64).min(1.0);
        let t = i as f64 / f64::from(RATE);
        *sample += (0.25 * envelope * (TAU * hz * t).sin()) as f32;
    }
}

/// A 2 ms click: a burst at 3 kHz that dies away quickly.
fn add_click(out: &mut [f32]) {
    let len = ((0.002 * f64::from(RATE)) as usize).min(out.len());
    for (i, sample) in out[..len].iter_mut().enumerate() {
        let t = i as f64 / f64::from(RATE);
        let decay = (-t / 0.0005).exp();
        *sample += (0.6 * decay * (TAU * 3000.0 * t).sin()) as f32;
    }
}

fn audio_file_name(duet: bool) -> &'static str {
    if duet {
        "test-duet.wav"
    } else {
        "test-song.wav"
    }
}

/// A 16-bit mono WAV file.
pub fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes()); // bytes per second
    out.extend_from_slice(&2u16.to_le_bytes()); // bytes per frame
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let value = (sample * f32::from(i16::MAX)) as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// Writes the test song and the test duet into new folders inside `parent`.
/// Refuses to touch folders that already exist.
pub fn write(parent: &Path) -> Result<()> {
    for duet in [false, true] {
        let name = if duet {
            "Karaoke Star - Test Duet"
        } else {
            "Karaoke Star - Test Song"
        };
        let folder = parent.join(name);
        if folder.exists() {
            bail!("{} already exists; delete it first", folder.display());
        }
        std::fs::create_dir_all(&folder)
            .with_context(|| format!("could not create {}", folder.display()))?;
        let song = generate(duet);
        std::fs::write(folder.join(format!("{name}.txt")), &song.text)?;
        std::fs::write(folder.join(audio_file_name(duet)), wav_bytes(&song.samples))?;
        println!("wrote {}", folder.display());
    }
    Ok(())
}

/// The test song in our cache folder (`~/.cache/karaoke-star/test-songs`),
/// written there first if it isn't yet. Returns the solo song's `.txt`.
pub fn ensure_in_cache() -> Result<PathBuf> {
    let dirs = directories::ProjectDirs::from("", "", "karaoke-star")
        .context("no home folder to keep the test song in")?;
    let parent = dirs.cache_dir().join("test-songs");
    let name = "Karaoke Star - Test Song";
    let song = parent.join(name).join(format!("{name}.txt"));
    if !song.exists() {
        // Start clean, in case an earlier write stopped halfway.
        if parent.exists() {
            std::fs::remove_dir_all(&parent)
                .with_context(|| format!("could not clear {}", parent.display()))?;
        }
        write(&parent)?;
    }
    Ok(song)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{self, NoteKind, timing};

    #[test]
    fn the_song_parses_cleanly() {
        let parsed = song::parse(generate(false).text.as_bytes()).expect("parses");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let voice = &parsed.song.voices[0];
        assert_eq!(voice.lines.len(), LINES);
        assert!(voice.lines.iter().all(|l| l.notes.len() == NOTES_PER_LINE));
        let kinds: Vec<NoteKind> = voice
            .lines
            .iter()
            .flat_map(|l| &l.notes)
            .map(|n| n.kind)
            .collect();
        assert!(kinds.contains(&NoteKind::Golden));
        assert!(kinds.contains(&NoteKind::Freestyle));
        assert!(kinds.contains(&NoteKind::Rap));
    }

    #[test]
    fn the_duet_parses_cleanly() {
        let parsed = song::parse(generate(true).text.as_bytes()).expect("parses");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let song = &parsed.song;
        assert!(song.is_duet());
        assert_eq!(song.voices[0].name.as_deref(), Some("Voice 1"));
        // P1 sings the even lines, P2 the odd ones, and both the last.
        assert_eq!(song.voices[0].lines.len(), 7);
        assert_eq!(song.voices[1].lines.len(), 6);
    }

    /// The click of every note must sit exactly where the parser says the
    /// note starts. This ties the audio to the file's timing.
    #[test]
    fn clicks_are_at_note_starts() {
        let generated = generate(false);
        let song = song::parse(generated.text.as_bytes()).expect("parses").song;
        for note in song.voices[0].lines.iter().flat_map(|l| &l.notes) {
            let at = timing::beat_to_seconds(&song, f64::from(note.start_beat));
            let index = (at * f64::from(RATE)).round() as usize;
            let before = generated.samples[index - 10..index]
                .iter()
                .fold(0.0f32, |m, s| m.max(s.abs()));
            let after = generated.samples[index..index + 48]
                .iter()
                .fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(
                before < 0.01,
                "sound before note at beat {}",
                note.start_beat
            );
            assert!(after > 0.3, "no click at beat {}", note.start_beat);
        }
    }

    #[test]
    fn pitch_to_frequency() {
        assert!((frequency(9) - 440.0).abs() < 1e-9);
        assert!((frequency(0) - 261.6256).abs() < 1e-3);
        assert!((frequency(-3) - 220.0).abs() < 1e-9);
    }

    #[test]
    fn wav_header() {
        let bytes = wav_bytes(&[0.0, 0.5, -0.5]);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(bytes.len(), 44 + 6);
        assert_eq!(
            u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
            RATE
        );
    }
}
