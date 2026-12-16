//! Lyric lines for the singing screen. SPEC section 8, "Singing": the
//! current line and the next one stand still at the bottom, syllables light
//! up when sung, and a tag says who sings.
//!
//! A duet has one list of lines per voice. Here they become one list of
//! phrases in time order. A line both voices sing with the same words at the
//! same time becomes one phrase sung "Together".
//!
//! Pure: a `Song` in, times in seconds out.

use super::Song;
use super::timing::beat_to_seconds;

/// A phrase stays current this long after its last syllable ends.
const HOLD_S: f64 = 0.1;

#[derive(Debug, Clone, PartialEq)]
pub struct Syllable {
    /// As written, with its spaces.
    pub text: String,
    pub start_s: f64,
    pub end_s: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Phrase {
    /// Indexes into `song.voices` of everyone who sings it.
    pub voices: Vec<usize>,
    pub syllables: Vec<Syllable>,
    pub start_s: f64,
    pub end_s: f64,
}

impl Phrase {
    pub fn is_together(&self) -> bool {
        self.voices.len() > 1
    }

    pub fn text(&self) -> String {
        self.syllables.iter().map(|s| s.text.as_str()).collect()
    }
}

/// A syllable as shown: without the `~` that marks a held vowel
/// ("Hel" "~lo" is "Hello", "a" "~" holds the "a").
pub fn shown(text: &str) -> String {
    text.replace('~', "")
}

/// All phrases of a song, sorted by start time. Lines without notes are left
/// out.
pub fn phrases(song: &Song) -> Vec<Phrase> {
    let mut phrases: Vec<Phrase> = Vec::new();
    for (voice_index, voice) in song.voices.iter().enumerate() {
        for line in &voice.lines {
            let syllables: Vec<Syllable> = line
                .notes
                .iter()
                .map(|note| Syllable {
                    text: shown(&note.text),
                    start_s: beat_to_seconds(song, f64::from(note.start_beat)),
                    end_s: beat_to_seconds(song, f64::from(note.end_beat())),
                })
                .collect();
            let (Some(first), Some(last)) = (syllables.first(), syllables.last()) else {
                continue;
            };
            let (start_s, end_s) = (first.start_s, last.end_s);

            // Same words at the same time in another voice: sung together.
            let same = phrases.iter_mut().find(|p| {
                !p.voices.contains(&voice_index)
                    && p.syllables.len() == syllables.len()
                    && p.syllables
                        .iter()
                        .zip(&syllables)
                        .all(|(a, b)| a.text.trim() == b.text.trim() && a.start_s == b.start_s)
            });
            match same {
                Some(phrase) => phrase.voices.push(voice_index),
                None => phrases.push(Phrase {
                    voices: vec![voice_index],
                    syllables,
                    start_s,
                    end_s,
                }),
            }
        }
    }
    phrases.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));
    phrases
}

/// Which phrases to show at `time_s`: the current one and the one after it.
/// The current phrase is the first that hasn't finished yet, so it appears
/// as soon as the one before it ends, however long the break.
pub fn current_and_next(phrases: &[Phrase], time_s: f64) -> (Option<usize>, Option<usize>) {
    let current = phrases.iter().position(|p| time_s < p.end_s + HOLD_S);
    let next = current.map(|i| i + 1).filter(|&i| i < phrases.len());
    (current, next)
}

/// How many syllables of a phrase have started at `time_s`: those light up.
pub fn sung_count(phrase: &Phrase, time_s: f64) -> usize {
    phrase
        .syllables
        .iter()
        .take_while(|s| time_s >= s.start_s)
        .count()
}

/// The syllable being sung at `time_s`, if one is: it starts at or before
/// then and hasn't ended.
pub fn active(phrase: &Phrase, time_s: f64) -> Option<usize> {
    phrase
        .syllables
        .iter()
        .position(|s| time_s >= s.start_s && time_s < s.end_s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::parse;

    fn song(text: &str) -> Song {
        parse(text.as_bytes()).expect("test song parses").song
    }

    #[test]
    fn held_vowels_lose_their_tilde() {
        assert_eq!(shown("~"), "");
        assert_eq!(shown("~d "), "d ");
        assert_eq!(shown("Hel"), "Hel");
    }

    #[test]
    fn the_active_syllable_is_the_one_being_sung() {
        let syllable = |start_s: f64, end_s: f64| Syllable {
            text: "la".into(),
            start_s,
            end_s,
        };
        let phrase = Phrase {
            voices: vec![0],
            syllables: vec![syllable(1.0, 1.5), syllable(2.0, 2.5)],
            start_s: 1.0,
            end_s: 2.5,
        };
        assert_eq!(active(&phrase, 0.5), None);
        assert_eq!(active(&phrase, 1.2), Some(0));
        // Between syllables nothing is lifted.
        assert_eq!(active(&phrase, 1.7), None);
        assert_eq!(active(&phrase, 2.0), Some(1));
        assert_eq!(active(&phrase, 2.5), None);
    }

    // 0.05 s per beat, beat 0 at 1 s.
    const SOLO: &str = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:1000\n\
                        : 0 4 0 Hel\n: 4 4 2 lo \n: 10 4 4 world\n- 20\n\
                        : 40 4 0 Sec\n: 44 4 0 ond\n- 50\n\
                        - 60\n\
                        : 100 10 0 last\nE\n";

    #[test]
    fn solo_phrases_in_seconds() {
        let phrases = phrases(&song(SOLO));
        assert_eq!(phrases.len(), 3, "the empty line is left out");
        assert_eq!(phrases[0].text(), "Hello world");
        assert_eq!(phrases[0].voices, vec![0]);
        assert!((phrases[0].start_s - 1.0).abs() < 1e-9);
        assert!((phrases[0].end_s - 1.7).abs() < 1e-9);
        assert!((phrases[2].start_s - 6.0).abs() < 1e-9);
    }

    #[test]
    fn current_changes_when_a_phrase_ends() {
        let phrases = phrases(&song(SOLO));
        assert_eq!(current_and_next(&phrases, 0.0), (Some(0), Some(1)));
        assert_eq!(current_and_next(&phrases, 1.75), (Some(0), Some(1)));
        // Just after the hold, the second phrase is current even though it
        // starts later.
        assert_eq!(current_and_next(&phrases, 1.85), (Some(1), Some(2)));
        assert_eq!(current_and_next(&phrases, 6.2), (Some(2), None));
        assert_eq!(current_and_next(&phrases, 99.0), (None, None));
    }

    #[test]
    fn syllables_light_up_when_they_start() {
        let phrases = phrases(&song(SOLO));
        let first = &phrases[0];
        assert_eq!(sung_count(first, 0.9), 0);
        assert_eq!(sung_count(first, 1.0), 1);
        assert_eq!(sung_count(first, 1.25), 2);
        assert_eq!(sung_count(first, 5.0), 3);
    }

    const DUET: &str = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n\
                        P1\n: 0 4 0 One\n- 10\n: 40 4 0 Both\n: 44 4 2  of us\n\
                        P2\n: 20 4 0 Two\n- 30\n: 40 4 -12 Both\n: 44 4 -10  of us\nE\n";

    #[test]
    fn duet_lines_interleave_and_shared_lines_merge() {
        let phrases = phrases(&song(DUET));
        let summary: Vec<(String, Vec<usize>)> = phrases
            .iter()
            .map(|p| (p.text(), p.voices.clone()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("One".to_string(), vec![0]),
                ("Two".to_string(), vec![1]),
                ("Both of us".to_string(), vec![0, 1]),
            ]
        );
        assert!(phrases[2].is_together());
    }

    #[test]
    fn different_words_at_the_same_time_stay_apart() {
        let text = DUET.replace(": 40 4 -12 Both", ": 40 4 -12 Not");
        assert_eq!(phrases(&song(&text)).len(), 4);
    }
}
