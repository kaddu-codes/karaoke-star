//! UltraStar songs: the data model, the parser and beat timing. SPEC section 4.
//!
//! Everything here is pure: bytes in, a `Song` out. No files, no SDL, no
//! FFmpeg. Looking up the files a song names is `library::files`.

pub mod identity;
pub mod lyrics;
mod parse;
mod text;
pub mod timing;

pub use parse::{Parsed, Rejected, looks_like_ultrastar, parse};

/// One song file, with every time already converted to seconds.
///
/// Field names carry their unit (`_s` is seconds), because the file format
/// mixes seconds, milliseconds and beats depending on the header and version.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub version: FormatVersion,
    pub title: String,
    pub artist: String,
    /// The file's `#BPM`. Real beats per minute are four times this; use
    /// `timing::seconds_per_beat` rather than this number directly.
    pub bpm: f64,
    /// Time from the start of the audio to beat 0.
    pub gap_s: f64,

    /// Audio file as written in the file: `#AUDIO`, else `#MP3`. `None` means
    /// the sound comes from the video.
    pub audio: Option<String>,
    pub vocals: Option<String>,
    pub instrumental: Option<String>,
    pub video: Option<String>,
    /// Video offset: see `timing::video_time`.
    pub video_gap_s: f64,
    pub cover: Option<String>,
    pub background: Option<String>,

    /// Play only from here (`#START`).
    pub start_s: Option<f64>,
    /// Stop here (`#END`).
    pub end_s: Option<f64>,
    pub preview_start_s: Option<f64>,
    pub medley_start_s: Option<f64>,
    pub medley_end_s: Option<f64>,

    pub year: Option<u32>,
    pub genre: Option<String>,
    pub language: Option<String>,
    pub edition: Option<String>,
    pub tags: Option<String>,
    pub creator: Option<String>,

    /// The voices in order. One for a normal song, two for a duet.
    pub voices: Vec<Voice>,
}

impl Song {
    pub fn is_duet(&self) -> bool {
        self.voices.len() > 1
    }
}

/// Which version of the format the file says it follows (`#VERSION`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatVersion {
    /// No `#VERSION`: most real songs.
    Unversioned,
    /// 1.x.x
    V1,
    /// 2.x.x, a draft that changes several units to milliseconds.
    V2,
}

/// One singer's part.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    /// The `P` number in the file: 1 for `P1`.
    pub number: u8,
    /// `#P1`, `#DUETSINGERP1` and so on, if given.
    pub name: Option<String>,
    pub lines: Vec<Line>,
}

/// A lyric line: the notes up to a `-` line break.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub notes: Vec<Note>,
    /// The beat of the `-` that ends this line. `None` for the last line.
    pub break_beat: Option<i32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub kind: NoteKind,
    /// Absolute beat, after `#RELATIVE` has been applied.
    pub start_beat: i32,
    pub length: i32,
    /// Semitones from C4: 0 = C4 = MIDI note 60.
    pub pitch: i32,
    /// The syllable exactly as written. A leading or trailing space separates
    /// words, so it is never trimmed.
    pub text: String,
    /// Line number in the file, for messages.
    pub source_line: usize,
}

impl Note {
    pub fn end_beat(&self) -> i32 {
        self.start_beat + self.length
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    /// `:`
    Normal,
    /// `*`
    Golden,
    /// `F`: shown, never scored.
    Freestyle,
    /// `R`: timing only, pitch is ignored.
    Rap,
    /// `G`
    GoldenRap,
}

impl NoteKind {
    pub fn is_golden(self) -> bool {
        matches!(self, NoteKind::Golden | NoteKind::GoldenRap)
    }

    pub fn is_scored(self) -> bool {
        self != NoteKind::Freestyle
    }

    pub fn uses_pitch(self) -> bool {
        matches!(self, NoteKind::Normal | NoteKind::Golden)
    }
}

/// Something wrong in a song file. `line` is 1-based; `None` means the file
/// as a whole (for example a missing header).
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub line: Option<usize>,
    pub message: String,
}

impl Problem {
    pub fn at(line: usize, message: impl Into<String>) -> Self {
        Problem {
            line: Some(line),
            message: message.into(),
        }
    }

    pub fn file(message: impl Into<String>) -> Self {
        Problem {
            line: None,
            message: message.into(),
        }
    }
}
