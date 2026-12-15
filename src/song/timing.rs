//! Beats to seconds. SPEC section 4, "Timing".

use super::Song;

/// The file's BPM is implicitly multiplied by 4, hence 15 instead of 60.
pub fn seconds_per_beat(bpm: f64) -> f64 {
    15.0 / bpm
}

/// Where a beat falls, in seconds from the start of the audio.
pub fn beat_to_seconds(song: &Song, beat: f64) -> f64 {
    song.gap_s + beat * seconds_per_beat(song.bpm)
}

/// The beat at a time in the audio. The inverse of `beat_to_seconds`.
pub fn seconds_to_beat(song: &Song, seconds: f64) -> f64 {
    (seconds - song.gap_s) / seconds_per_beat(song.bpm)
}

/// Where the video should be for a given audio position.
///
/// The format document says a positive `#VIDEOGAP` delays the video.
/// UltraStar Deluxe does the opposite, and songs are made and tested with it,
/// so we follow UltraStar Deluxe: `video_time = VIDEOGAP + audio_time`.
/// A negative result means the video hasn't started: show the fallback.
/// SPEC section 4. The owner should confirm this with real songs.
pub fn video_time(song: &Song, audio_s: f64) -> f64 {
    song.video_gap_s + audio_s
}

/// End of the last note of any voice, in seconds. A stand-in for the song's
/// length when the audio's real length isn't known.
pub fn last_note_end_s(song: &Song) -> f64 {
    let last_beat = song
        .voices
        .iter()
        .flat_map(|voice| &voice.lines)
        .flat_map(|line| &line.notes)
        .map(|note| note.end_beat())
        .max()
        .unwrap_or(0);
    beat_to_seconds(song, f64::from(last_beat))
}

/// Where the preview in the song list starts: `#PREVIEWSTART`, else the medley
/// start, else a quarter into the song. Pass the audio's length if known.
pub fn preview_start_s(song: &Song, audio_length_s: Option<f64>) -> f64 {
    if let Some(start) = song.preview_start_s.or(song.medley_start_s) {
        return start;
    }
    audio_length_s.unwrap_or_else(|| last_note_end_s(song)) / 4.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::parse;

    fn song(text: &str) -> Song {
        parse(text.as_bytes()).expect("test song parses").song
    }

    const BASIC: &str = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:2000\n\
                         : 0 4 0 a\n: 100 20 0 b\nE\n";

    #[test]
    fn beat_zero_is_the_gap() {
        let song = song(BASIC);
        assert_eq!(beat_to_seconds(&song, 0.0), 2.0);
    }

    #[test]
    fn bpm_is_quartered() {
        // #BPM:300 means 1200 beats per minute, 0.05 s per beat.
        let song = song(BASIC);
        assert!((seconds_per_beat(song.bpm) - 0.05).abs() < 1e-12);
        assert!((beat_to_seconds(&song, 100.0) - 7.0).abs() < 1e-9);
        assert!((seconds_to_beat(&song, 7.0) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn video_follows_ultrastar_deluxe() {
        let mut song = song(BASIC);
        song.video_gap_s = 1.5;
        assert_eq!(video_time(&song, 10.0), 11.5);
        song.video_gap_s = -3.0;
        assert!(video_time(&song, 2.0) < 0.0);
    }

    #[test]
    fn preview_start_fallbacks() {
        let mut song = song(BASIC);
        // Last note ends at beat 120: 2 + 120 * 0.05 = 8 s.
        assert!((preview_start_s(&song, None) - 2.0).abs() < 1e-9);
        assert_eq!(preview_start_s(&song, Some(200.0)), 50.0);
        song.medley_start_s = Some(30.0);
        assert_eq!(preview_start_s(&song, Some(200.0)), 30.0);
        song.preview_start_s = Some(12.0);
        assert_eq!(preview_start_s(&song, Some(200.0)), 12.0);
    }
}
