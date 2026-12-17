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
/// SPEC section 4. Worth confirming with real songs.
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

/// The first note is always at least this long after singing starts, so
/// singers see it coming. SPEC section 5, "Lead-in".
pub const LEAD_IN_S: f64 = 3.0;

/// Start of the first note of any voice at or after `from_s`, in seconds.
pub fn first_note_s(song: &Song, from_s: f64) -> Option<f64> {
    song.voices
        .iter()
        .flat_map(|voice| &voice.lines)
        .flat_map(|line| &line.notes)
        .map(|note| beat_to_seconds(song, f64::from(note.start_beat)))
        .filter(|&s| s >= from_s)
        .min_by(f64::total_cmp)
}

/// How much silence to play before `start_s` (`#START` or 0), so the first
/// note comes `LEAD_IN_S` after singing starts. 0 when it already does.
pub fn lead_in_s(song: &Song, start_s: f64) -> f64 {
    first_note_s(song, start_s).map_or(0.0, |first| (LEAD_IN_S - (first - start_s)).max(0.0))
}

/// SPEC section 8, "Skipping": an intro or outro without lyrics this long
/// can be skipped. Breaks in the middle can't.
pub const SKIP_GAP_S: f64 = 10.0;
/// The offer goes away when skipping would save less than this.
const SKIP_SAVES_S: f64 = 2.0;
/// The outro is offered this long after the last note ends, once its
/// syllable has been seen to finish.
const OUTRO_AFTER_S: f64 = 1.0;

/// Where a skip goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SkipTo {
    /// Past the intro, to this time: `LEAD_IN_S` before the first note, so
    /// singers see it coming.
    Notes(f64),
    /// Past the outro: the song is over.
    End,
}

/// A skip on offer at some time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skip {
    pub to: SkipTo,
    /// How long it has been on offer, and how long it stays, in seconds.
    pub shown_s: f64,
    pub left_s: f64,
}

/// What can be skipped at `t`. `start_s` is where singing starts (`#START`
/// or 0), `end_s` where the song ends; all three in note time.
pub fn skip_at(song: &Song, start_s: f64, end_s: f64, t: f64) -> Option<Skip> {
    if let Some(first) = first_note_s(song, start_s)
        && first - start_s >= SKIP_GAP_S
    {
        let to = first - LEAD_IN_S;
        let until = to - SKIP_SAVES_S;
        if t >= start_s && t < until {
            return Some(Skip {
                to: SkipTo::Notes(to),
                shown_s: t - start_s,
                left_s: until - t,
            });
        }
    }
    let last = last_note_end_s(song);
    let (from, until) = (last + OUTRO_AFTER_S, end_s - SKIP_SAVES_S);
    if end_s - last >= SKIP_GAP_S && t >= from && t < until {
        return Some(Skip {
            to: SkipTo::End,
            shown_s: t - from,
            left_s: until - t,
        });
    }
    None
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
    fn songs_that_start_singing_at_once_get_a_lead_in() {
        // The first note at 2 s: one more second makes three.
        let mut song = song(BASIC);
        assert!((lead_in_s(&song, 0.0) - 1.0).abs() < 1e-9);
        // At 0.2 s, like Freedom Call's "Farewell": 2.8 s.
        song.gap_s = 0.2;
        assert!((lead_in_s(&song, 0.0) - 2.8).abs() < 1e-9);
        // Three seconds or more in: none.
        song.gap_s = 3.0;
        assert_eq!(lead_in_s(&song, 0.0), 0.0);
        song.gap_s = 20.0;
        assert_eq!(lead_in_s(&song, 0.0), 0.0);
        // From #START: notes before it don't count. With the gap at 2 s the
        // notes are at 2 s and 7 s; from 6 s the next is 1 s away.
        song.gap_s = 2.0;
        assert!((lead_in_s(&song, 6.0) - 2.0).abs() < 1e-9);
        assert_eq!(first_note_s(&song, 6.0), Some(7.0));
        // No notes after the start: nothing to wait for.
        assert_eq!(lead_in_s(&song, 100.0), 0.0);
    }

    #[test]
    fn the_earlier_part_of_a_duet_counts() {
        let duet = song(
            "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n\
             P1\n: 40 4 0 a\nP2\n: 10 4 0 b\nE\n",
        );
        // P2's note at beat 10 is at 0.5 s.
        assert_eq!(first_note_s(&duet, 0.0), Some(0.5));
        assert!((lead_in_s(&duet, 0.0) - 2.5).abs() < 1e-9);
    }

    #[test]
    fn long_intros_and_outros_can_be_skipped_but_not_breaks() {
        // Notes from 12 s to 13 s and 30 s to 31 s; the song ends at 50 s.
        let text = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:12000\n\
                    : 0 20 0 a\n- 30\n: 360 20 0 b\nE\n";
        let song = song(text);
        let at = |t: f64| skip_at(&song, 0.0, 50.0, t);
        // The intro: to 3 s before the first note, offered until 2 s before that.
        let intro = at(0.0).expect("intro");
        assert_eq!(intro.to, SkipTo::Notes(9.0));
        assert_eq!((intro.shown_s, intro.left_s), (0.0, 7.0));
        assert!(at(6.9).is_some());
        assert_eq!(at(7.0), None);
        // A break of 17 s in the middle: nothing.
        assert_eq!(at(20.0), None);
        // The outro: from a second after the last note to 2 s before the end.
        assert_eq!(at(31.9), None);
        let outro = at(32.0).expect("outro");
        assert_eq!(outro.to, SkipTo::End);
        assert!(at(47.9).is_some());
        assert_eq!(at(48.0), None);
    }

    #[test]
    fn short_intros_and_outros_are_not_offered() {
        // 9 s of intro, 9 s of outro.
        let text = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:9000\n: 0 20 0 a\nE\n";
        let song = song(text);
        for t in [0.0, 5.0, 11.0, 15.0] {
            assert_eq!(skip_at(&song, 0.0, 19.0, t), None, "{t}");
        }
        // With #START at 2 s the intro counts from there: 7 s.
        assert_eq!(skip_at(&song, 2.0, 30.0, 3.0), None);
        // A song cut by #END before its last note has no outro.
        assert_eq!(skip_at(&song, 0.0, 9.5, 9.6), None);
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
