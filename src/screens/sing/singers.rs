//! Who sings in which lane, and the blocks each singer's voice leaves on
//! the note grid. SPEC section 8, "Singing" and "Lanes".
//!
//! Pure: no SDL. The screen feeds in what the mics heard, already turned
//! into song time.

use std::collections::VecDeque;

use super::view::TimedVoice;
use crate::audio::pitch::nearest_octave;

/// One lane: which voice's notes it shows and which player slots sing in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneSpec {
    pub voice: usize,
    pub singers: Vec<usize>,
}

/// The lanes for a song with `voices` parts and one singer per entry of
/// `parts` (singer `i` sings part `parts[i]` of a duet). SPEC section 8:
///
/// | Singers | Normal song                      | Duet                     |
/// |---------|----------------------------------|--------------------------|
/// | 0       | one lane per part, to watch                                 ||
/// | 1       | one tall lane                    | one lane, their part     |
/// | 2 to 4  | two lanes, P1+P2 and P3+P4 (two each at most) | one lane per part sung |
pub fn lanes(voices: usize, parts: &[usize]) -> Vec<LaneSpec> {
    let duet = voices > 1;
    let singers = parts.len().min(4);
    if singers == 0 {
        return (0..voices.clamp(1, 2))
            .map(|voice| LaneSpec {
                voice,
                singers: Vec::new(),
            })
            .collect();
    }
    if duet {
        let mut out: Vec<LaneSpec> = Vec::new();
        for voice in 0..2 {
            let singing: Vec<usize> = (0..singers).filter(|&i| parts[i].min(1) == voice).collect();
            if !singing.is_empty() {
                out.push(LaneSpec {
                    voice,
                    singers: singing,
                });
            }
        }
        return out;
    }
    if singers == 1 {
        return vec![LaneSpec {
            voice: 0,
            singers: vec![0],
        }];
    }
    let first = singers.div_ceil(2);
    vec![
        LaneSpec {
            voice: 0,
            singers: (0..first).collect(),
        },
        LaneSpec {
            voice: 0,
            singers: (first..singers).collect(),
        },
    ]
}

/// SPEC section 8, "Players": two players take parts 1 and 2; with three
/// or four, P1 and P2 take part 1 and the others part 2.
pub fn default_part(slot: usize, players: usize) -> usize {
    if players <= 2 {
        slot % 2
    } else {
        usize::from(slot >= 2)
    }
}

/// How long blocks are kept after they end: past the left edge at the
/// slowest scroll speed.
pub const KEEP_S: f64 = 3.0;
/// A block next to the one before stays at that one's semitone until the
/// voice is this far past the half-way point, so a voice between two
/// semitones doesn't flicker.
const HOLD_SEMITONE: f64 = 0.2;
/// The marker stays this long after the voice stops, so it doesn't flicker.
const MARKER_HOLD_S: f64 = 0.15;
/// Without a note to compare with, look this far for the nearest one.
const TARGET_SEARCH_S: f64 = 2.0;

/// What a singer sang during some beats of one note, on the note grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SungBlock {
    pub start_s: f64,
    pub end_s: f64,
    /// Semitones from C4, a whole number: the note's pitch when on it.
    pub pitch: f64,
    /// Close enough to the note: drawn on it, in the full player colour.
    pub on_note: bool,
    /// On a golden note: drawn in gold when on it.
    pub golden: bool,
    start_beat: i64,
    end_beat: i64,
    /// Index of the note in the voice.
    pub note: usize,
}

/// The steps heard during the current beat, which isn't over yet.
#[derive(Debug, Clone, Default)]
struct Beat {
    index: i64,
    steps: usize,
    /// Steps louder than the sensitivity, pitch or not: rap needs only these.
    loud: usize,
    /// Voiced steps, in semitones from C4, not yet moved by octaves.
    pitches: Vec<f64>,
}

/// One singer's blocks, built beat by beat from what the mic heard.
#[derive(Debug, Clone)]
pub struct Sung {
    /// Within this many semitones of the note (in any octave) a block is
    /// drawn on it: the singer's difficulty's tolerance, as in scoring.
    snap: f64,
    blocks: VecDeque<SungBlock>,
    beat: Option<Beat>,
    /// The newest step, in song time.
    newest_s: Option<f64>,
    /// The marker: the newest voiced pitch on the grid and when it was.
    marker: Option<(f64, f64)>,
}

impl Sung {
    pub fn new(snap: f64) -> Sung {
        Sung {
            snap,
            blocks: VecDeque::new(),
            beat: None,
            newest_s: None,
            marker: None,
        }
    }

    /// Adds what was heard at `song_s`. `midi` is the raw MIDI note, `None`
    /// for no clear pitch; `loud` whether there was sound above the
    /// sensitivity.
    pub fn add(&mut self, song_s: f64, midi: Option<f32>, loud: bool, voice: &TimedVoice) {
        // Out of order (a jump the screen didn't tell us about): start over.
        if self.newest_s.is_some_and(|newest| newest > song_s) {
            self.clear();
        }
        self.newest_s = Some(song_s);
        let index = ((song_s - voice.gap_s) / voice.beat_s).floor() as i64;
        if self.beat.as_ref().is_some_and(|b| b.index != index) {
            self.finish_beat(voice);
        }
        let beat = self.beat.get_or_insert_with(|| Beat {
            index,
            ..Beat::default()
        });
        beat.steps += 1;
        beat.loud += usize::from(loud || midi.is_some());
        if let Some(midi) = midi {
            let sung = f64::from(midi) - 60.0;
            beat.pitches.push(sung);
            let previous = self.marker.map(|(_, pitch)| pitch);
            let pitch = match target_pitch(voice, song_s) {
                Some(target) => on_grid(sung, f64::from(target), previous, self.snap),
                None => on_grid(sung, previous.unwrap_or(sung), previous, self.snap),
            };
            self.marker = Some((song_s, pitch.0));
        }
    }

    /// The beat is over: its block joins the one before or is added.
    fn finish_beat(&mut self, voice: &TimedVoice) {
        let Some(beat) = self.beat.take() else {
            return;
        };
        let Some(block) = self.block_for(&beat, voice) else {
            return;
        };
        match self.blocks.back_mut() {
            Some(last) if continues(last, &block) => {
                last.end_beat = block.end_beat;
                last.end_s = block.end_s;
            }
            _ => self.blocks.push_back(block),
        }
    }

    /// The block for one beat, if it was sung during a note.
    fn block_for(&self, beat: &Beat, voice: &TimedVoice) -> Option<SungBlock> {
        let (note_index, note) = voice.notes.iter().enumerate().find(|(_, n)| {
            i64::from(n.start_beat) <= beat.index && beat.index < i64::from(n.end_beat)
        })?;
        // Mostly silent (or, on a sung note, mostly without a pitch): no
        // block, and the next one starts afresh.
        let heard = if note.kind.uses_pitch() {
            beat.pitches.len()
        } else {
            beat.loud
        };
        if heard == 0 || heard * 2 < beat.steps {
            return None;
        }
        let target = f64::from(note.pitch);
        let (pitch, on_note) = if note.kind.uses_pitch() {
            let mut pitches = beat.pitches.clone();
            pitches.sort_by(f64::total_cmp);
            let sung = pitches[pitches.len() / 2];
            // The block before, if this one continues it.
            let previous = self
                .blocks
                .back()
                .filter(|b| b.end_beat == beat.index && b.note == note_index)
                .map(|b| b.pitch);
            on_grid(sung, target, previous, self.snap)
        } else if note.kind.is_scored() {
            // Rap is hit by any voice.
            (target, true)
        } else {
            // Freestyle is never scored.
            return None;
        };
        let start_s = voice.gap_s + beat.index as f64 * voice.beat_s;
        Some(SungBlock {
            start_s,
            end_s: start_s + voice.beat_s,
            pitch,
            on_note,
            golden: note.kind.is_golden(),
            start_beat: beat.index,
            end_beat: beat.index + 1,
            note: note_index,
        })
    }

    /// The blocks to draw, up to `until_s`: the finished ones and the beat
    /// being sung now, cut off at `until_s`.
    pub fn blocks_until(&self, until_s: f64, voice: &TimedVoice, out: &mut Vec<SungBlock>) {
        out.clear();
        let cut = |block: &SungBlock| SungBlock {
            end_s: block.end_s.min(until_s),
            ..*block
        };
        out.extend(
            self.blocks
                .iter()
                .take_while(|b| b.start_s < until_s)
                .map(cut),
        );
        // The beat being sung, as it would end now.
        let Some(block) = self.beat.as_ref().and_then(|b| self.block_for(b, voice)) else {
            return;
        };
        if block.start_s >= until_s {
            return;
        }
        match (self.blocks.back(), out.last_mut()) {
            (Some(finished), Some(last)) if continues(finished, &block) => {
                last.end_s = block.end_s.min(until_s);
            }
            _ => out.push(cut(&block)),
        }
    }

    /// The marker's pitch at `song_s`, if the voice was heard just before.
    pub fn marker_at(&self, song_s: f64) -> Option<f64> {
        let (at_s, pitch) = self.marker?;
        (song_s - at_s <= MARKER_HOLD_S).then_some(pitch)
    }

    /// When the newest step was heard, in song time.
    pub fn newest_s(&self) -> Option<f64> {
        self.newest_s
    }

    /// Drops blocks that ended long before `now_s`.
    pub fn forget_before(&mut self, now_s: f64) {
        while self
            .blocks
            .front()
            .is_some_and(|b| b.end_s < now_s - KEEP_S)
        {
            self.blocks.pop_front();
        }
    }

    pub fn clear(&mut self) {
        *self = Sung::new(self.snap);
    }
}

/// Whether `next` carries on `last`: the next beat of the same note, at the
/// same pitch.
fn continues(last: &SungBlock, next: &SungBlock) -> bool {
    last.end_beat == next.start_beat && last.note == next.note && last.pitch == next.pitch
}

/// `sung` moved to the octave of `target` and onto the grid: the target if
/// within `snap`, else the nearest semitone, or `previous` while
/// the voice is not clearly past the half-way point from it. Gives the
/// pitch and whether it is on the target.
fn on_grid(sung: f64, target: f64, previous: Option<f64>, snap: f64) -> (f64, bool) {
    let sung = nearest_octave(sung, target);
    if (sung - target).abs() <= snap {
        return (target, true);
    }
    match previous {
        Some(previous) if (sung - previous).abs() <= 0.5 + HOLD_SEMITONE => (previous, false),
        _ => (sung.round(), false),
    }
}

/// The pitch to compare with at `song_s`: the note sung then, else the
/// nearest note within a couple of seconds.
fn target_pitch(voice: &TimedVoice, song_s: f64) -> Option<i32> {
    let pitched = voice.notes.iter().filter(|n| n.kind.uses_pitch());
    if let Some(note) = pitched
        .clone()
        .find(|n| n.start_s <= song_s && song_s < n.end_s)
    {
        return Some(note.pitch);
    }
    pitched
        .map(|n| {
            let distance = if song_s < n.start_s {
                n.start_s - song_s
            } else {
                song_s - n.end_s
            };
            (distance, n.pitch)
        })
        .filter(|(distance, _)| *distance <= TARGET_SEARCH_S)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, pitch)| pitch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song;

    fn voice() -> TimedVoice {
        // #BPM 300: a beat is 0.05 s. Notes at 0-1 s (pitch 7) and 2-3 s
        // (pitch 12), with #GAP 0.
        let text = "#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n\
                    : 0 20 7 a\n: 40 20 12 b\nE\n";
        let song = song::parse(text.as_bytes()).expect("parses").song;
        TimedVoice::new(&song, &song.voices[0])
    }

    fn slots(lanes: &[LaneSpec]) -> Vec<(usize, Vec<usize>)> {
        lanes.iter().map(|l| (l.voice, l.singers.clone())).collect()
    }

    #[test]
    fn lanes_follow_the_table() {
        assert_eq!(slots(&lanes(1, &[])), [(0, vec![])]);
        assert_eq!(slots(&lanes(2, &[])), [(0, vec![]), (1, vec![])]);
        assert_eq!(slots(&lanes(1, &[0])), [(0, vec![0])]);
        assert_eq!(slots(&lanes(2, &[0])), [(0, vec![0])]);
        assert_eq!(slots(&lanes(2, &[1])), [(1, vec![0])]);
        assert_eq!(slots(&lanes(1, &[0, 1])), [(0, vec![0]), (0, vec![1])]);
        assert_eq!(slots(&lanes(2, &[0, 1])), [(0, vec![0]), (1, vec![1])]);
        assert_eq!(slots(&lanes(2, &[1, 1])), [(1, vec![0, 1])]);
        assert_eq!(
            slots(&lanes(1, &[0, 0, 0])),
            [(0, vec![0, 1]), (0, vec![2])]
        );
        assert_eq!(
            slots(&lanes(2, &[0, 0, 1, 1])),
            [(0, vec![0, 1]), (1, vec![2, 3])]
        );
        assert_eq!(
            slots(&lanes(2, &[0, 1, 0, 1])),
            [(0, vec![0, 2]), (1, vec![1, 3])]
        );
        // Never more than two lanes or four singers.
        assert_eq!(lanes(1, &[0; 6]).len(), 2);
        assert_eq!(lanes(1, &[0; 6])[1].singers, vec![2, 3]);
    }

    #[test]
    fn default_parts_follow_the_spec() {
        let parts = |n: usize| (0..n).map(|s| default_part(s, n)).collect::<Vec<_>>();
        assert_eq!(parts(1), [0]);
        assert_eq!(parts(2), [0, 1]);
        assert_eq!(parts(3), [0, 0, 1]);
        assert_eq!(parts(4), [0, 0, 1, 1]);
    }

    /// Medium's tolerance.
    const MEDIUM: f64 = 1.5;

    /// Steps every 10 ms from `from_s` to `to_s`, all at `midi`.
    fn sing(sung: &mut Sung, voice: &TimedVoice, from_s: f64, to_s: f64, midi: Option<f32>) {
        let mut t = from_s;
        while t < to_s {
            sung.add(t, midi, midi.is_some(), voice);
            t += 0.01;
        }
    }

    fn blocks(sung: &Sung, voice: &TimedVoice) -> Vec<SungBlock> {
        let mut out = Vec::new();
        sung.blocks_until(f64::MAX, voice, &mut out);
        out
    }

    #[test]
    fn a_held_note_is_one_block_on_the_note() {
        let voice = voice();
        let mut sung = Sung::new(MEDIUM);
        // G4 (pitch 7) through the first note, 0 to 1 s.
        sing(&mut sung, &voice, 0.0, 1.0, Some(67.0));
        let blocks = blocks(&sung, &voice);
        assert_eq!(blocks.len(), 1, "{blocks:?}");
        assert_eq!(blocks[0].pitch, 7.0);
        assert!(blocks[0].on_note);
        assert!(blocks[0].start_s.abs() < 1e-9);
        assert!((blocks[0].end_s - 1.0).abs() < 1e-9);
    }

    #[test]
    fn close_and_deep_voices_snap_to_the_note() {
        let voice = voice();
        for midi in [66.4, 67.9, 55.0, 43.5] {
            let mut sung = Sung::new(MEDIUM);
            sing(&mut sung, &voice, 0.0, 0.5, Some(midi));
            let blocks = blocks(&sung, &voice);
            assert!(
                blocks.iter().all(|b| b.on_note && b.pitch == 7.0),
                "{midi}: {blocks:?}"
            );
        }
    }

    #[test]
    fn off_the_note_is_the_nearest_semitone() {
        let voice = voice();
        let mut sung = Sung::new(MEDIUM);
        // A4 is two above the note: not snapped. An octave down too.
        sing(&mut sung, &voice, 0.0, 0.5, Some(57.2));
        let blocks = blocks(&sung, &voice);
        assert!(
            blocks.iter().all(|b| !b.on_note && b.pitch == 9.0),
            "{blocks:?}"
        );
    }

    #[test]
    fn easier_difficulties_snap_from_further_away() {
        let voice = voice();
        // Two semitones flat of the G4 note.
        let mut easy = Sung::new(2.5);
        let mut medium = Sung::new(MEDIUM);
        sing(&mut easy, &voice, 0.0, 0.5, Some(65.0));
        sing(&mut medium, &voice, 0.0, 0.5, Some(65.0));
        assert!(blocks(&easy, &voice).iter().all(|b| b.on_note));
        assert!(blocks(&medium, &voice).iter().all(|b| !b.on_note));
    }

    #[test]
    fn a_voice_between_two_semitones_does_not_flicker() {
        let voice = voice();
        let mut sung = Sung::new(MEDIUM);
        // Around 9.5 (2.5 above the note), wobbling across the half-way point.
        let mut t = 0.0;
        let mut up = true;
        while t < 1.0 {
            sung.add(t, Some(if up { 69.6 } else { 69.4 }), true, &voice);
            up = !up;
            t += 0.01;
        }
        let blocks = blocks(&sung, &voice);
        assert_eq!(blocks.len(), 1, "{blocks:?}");
    }

    #[test]
    fn nothing_is_drawn_between_notes_or_in_silence() {
        let voice = voice();
        let mut sung = Sung::new(MEDIUM);
        // 1 to 2 s has no note.
        sing(&mut sung, &voice, 1.0, 2.0, Some(67.0));
        assert!(blocks(&sung, &voice).is_empty());
        // But the marker shows the voice, near the next note's octave.
        assert_eq!(sung.marker_at(2.0), Some(7.0));
        // A silent stretch splits a note into two blocks.
        let mut sung = Sung::new(MEDIUM);
        sing(&mut sung, &voice, 0.0, 0.3, Some(67.0));
        sing(&mut sung, &voice, 0.3, 0.5, None);
        sing(&mut sung, &voice, 0.5, 0.9, Some(67.0));
        assert_eq!(blocks(&sung, &voice).len(), 2);
        assert_eq!(sung.marker_at(0.9), Some(7.0));
        assert_eq!(sung.marker_at(1.2), None);
    }

    #[test]
    fn the_beat_being_sung_shows_and_is_cut_at_the_time_asked() {
        let voice = voice();
        let mut sung = Sung::new(MEDIUM);
        sing(&mut sung, &voice, 0.0, 0.42, Some(67.0));
        let mut out = Vec::new();
        sung.blocks_until(0.42, &voice, &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!((out[0].end_s - 0.42).abs() < 1e-9);
        sung.blocks_until(0.2, &voice, &mut out);
        assert!((out[0].end_s - 0.2).abs() < 1e-9);
    }

    #[test]
    fn old_blocks_are_forgotten_and_jumps_start_over() {
        let voice = voice();
        let mut sung = Sung::new(MEDIUM);
        sing(&mut sung, &voice, 0.0, 1.0, Some(67.0));
        sing(&mut sung, &voice, 2.0, 2.5, Some(72.0));
        sung.forget_before(4.5);
        assert_eq!(blocks(&sung, &voice).len(), 1);
        sung.add(0.5, Some(67.0), true, &voice);
        assert_eq!(sung.newest_s(), Some(0.5));
        assert!(blocks(&sung, &voice).len() <= 1);
    }
}
