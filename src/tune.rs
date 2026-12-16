//! A song's tune for the start screen: when its notes fall and how high
//! they are, in seconds of the audio. Pure: the time always comes from the
//! audio clock (rule 1). The beat comes from the music itself
//! (`audio::beats`): the file's BPM and GAP don't give it.

use crate::song::{NoteKind, Song, timing};

/// The tune's notes span this many steps of height on the start screen.
pub const HEIGHTS: f32 = 10.0;

/// One note: start and length in seconds, height 0 to `HEIGHTS`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TuneNote {
    pub start_s: f64,
    pub length_s: f64,
    pub height: f32,
    pub golden: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tune {
    /// The first voice's notes, in order.
    pub notes: Vec<TuneNote>,
}

impl Tune {
    pub fn of(song: &Song) -> Tune {
        let notes: Vec<_> = song
            .voices
            .first()
            .map(|voice| voice.lines.iter().flat_map(|line| &line.notes).collect())
            .unwrap_or_default();
        let low = notes.iter().map(|n| n.pitch).min().unwrap_or(0);
        let high = notes.iter().map(|n| n.pitch).max().unwrap_or(0);
        let range = (high - low) as f32;
        // A narrow tune sits in the middle; a wide one is squeezed in.
        let (scale, lift) = if range <= HEIGHTS {
            (1.0, (HEIGHTS - range) / 2.0)
        } else {
            (HEIGHTS / range, 0.0)
        };
        let beat = timing::seconds_per_beat(song.bpm);
        Tune {
            notes: notes
                .iter()
                .map(|n| TuneNote {
                    start_s: timing::beat_to_seconds(song, f64::from(n.start_beat)),
                    length_s: f64::from(n.length) * beat,
                    height: (n.pitch - low) as f32 * scale + lift,
                    golden: matches!(n.kind, NoteKind::Golden | NoteKind::GoldenRap),
                })
                .collect(),
        }
    }
}

/// The height at `t` of a marker singing `notes`: on a note while it lasts,
/// gliding to the next between them.
pub fn marker_height(notes: &[TuneNote], t: f64) -> f32 {
    let Some(next) = notes.iter().position(|n| t < n.start_s + n.length_s) else {
        return notes.last().map_or(HEIGHTS / 2.0, |n| n.height);
    };
    let to = notes[next];
    let Some(from) = next.checked_sub(1).map(|k| notes[k]) else {
        return to.height;
    };
    let gap_from = from.start_s + from.length_s;
    let u = if to.start_s > gap_from {
        ((t - gap_from) / (to.start_s - gap_from)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let eased = (u * u * (3.0 - 2.0 * u)) as f32;
    from.height * (1.0 - eased) + to.height * eased
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::parse;

    fn song(text: &str) -> Song {
        match parse(text.as_bytes()) {
            Ok(parsed) => parsed.song,
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn notes_get_seconds_and_heights() {
        // BPM 150: a file beat is 0.1 s.
        let tune = Tune::of(&song(
            "#TITLE:t\n#ARTIST:a\n#MP3:a.mp3\n#BPM:150\n#GAP:1000\n: 0 4 2 la\n* 8 2 6 la\n: 12 2 4 la\nE\n",
        ));
        let n = &tune.notes;
        assert_eq!(n.len(), 3);
        assert!((n[1].start_s - 1.8).abs() < 1e-9 && (n[1].length_s - 0.2).abs() < 1e-9);
        // Range 4 sits in the middle of 10: 3 up.
        assert_eq!([n[0].height, n[1].height, n[2].height], [3.0, 7.0, 5.0]);
        assert!(n[1].golden && !n[0].golden);
    }

    #[test]
    fn a_wide_tune_is_squeezed_in() {
        let tune = Tune::of(&song(
            "#TITLE:t\n#ARTIST:a\n#MP3:a.mp3\n#BPM:150\n: 0 2 -10 la\n: 4 2 10 la\nE\n",
        ));
        assert_eq!(tune.notes[0].height, 0.0);
        assert_eq!(tune.notes[1].height, HEIGHTS);
    }

    #[test]
    fn the_marker_holds_then_glides() {
        let note = |start_s, height| TuneNote {
            start_s,
            length_s: 1.0,
            height,
            golden: false,
        };
        let notes = [note(0.0, 2.0), note(2.0, 6.0)];
        assert_eq!(marker_height(&notes, 0.5), 2.0);
        assert_eq!(marker_height(&notes, 1.5), 4.0);
        assert_eq!(marker_height(&notes, 2.5), 6.0);
        assert_eq!(marker_height(&notes, 9.0), 6.0);
        assert_eq!(marker_height(&[], 1.0), HEIGHTS / 2.0);
    }
}
