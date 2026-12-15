//! The UltraStar `.txt` parser. SPEC section 4.
//!
//! Generous by design: real songs break the rules, and we play anything we can
//! make sense of. A problem that loses nothing is not reported. A problem that
//! loses a line or changes how the song plays is a warning. A song is rejected
//! only if it can't be sung at all.

use std::collections::HashMap;

use super::text::{decode, split_lines};
use super::timing::beat_to_seconds;
use super::{FormatVersion, Line, Note, NoteKind, Problem, Song, Voice};

/// A song that can be played, and what was odd about it.
#[derive(Debug)]
pub struct Parsed {
    pub song: Song,
    pub warnings: Vec<Problem>,
}

/// A song that can't be played. `errors` says why.
#[derive(Debug, thiserror::Error)]
#[error("{}", join_messages(.errors))]
pub struct Rejected {
    pub errors: Vec<Problem>,
    pub warnings: Vec<Problem>,
}

fn join_messages(problems: &[Problem]) -> String {
    let messages: Vec<&str> = problems.iter().map(|p| p.message.as_str()).collect();
    messages.join("; ")
}

/// True if the file has a header that only UltraStar files have, so that a
/// stray `readme.txt` in a song folder isn't reported as a broken song.
pub fn looks_like_ultrastar(bytes: &[u8]) -> bool {
    let (text, _) = decode(bytes);
    split_lines(&text).iter().any(|(_, line)| {
        split_header(line).is_some_and(|(key, _)| {
            matches!(key.as_str(), "TITLE" | "ARTIST" | "BPM" | "MP3" | "AUDIO")
        })
    })
}

/// Parses a song file.
pub fn parse(bytes: &[u8]) -> Result<Parsed, Rejected> {
    let mut warnings = Vec::new();
    let mut errors = Vec::new();

    let (text, encoding_warning) = decode(bytes);
    warnings.extend(encoding_warning);

    // Split the file into headers and body lines. Everything after `E` is
    // ignored.
    let mut headers = Headers::default();
    let mut body: Vec<(usize, &str)> = Vec::new();
    for (number, line) in split_lines(&text) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "E" {
            break;
        }
        if trimmed.starts_with('#') {
            if !body.is_empty() {
                warnings.push(Problem::at(number, "header after the notes"));
            }
            headers.add(number, trimmed, &mut warnings);
        } else {
            body.push((number, line));
        }
    }

    let version = read_version(&headers, &mut warnings);
    // `#VIDEOGAP`, `#START` and `#PREVIEWSTART` are in seconds, except in the
    // draft version 2, which uses milliseconds. `#END` is always milliseconds.
    let to_seconds = if version == FormatVersion::V2 {
        0.001
    } else {
        1.0
    };

    let title = headers.text("TITLE");
    let artist = headers.text("ARTIST");
    if title.is_none() {
        errors.push(Problem::file("#TITLE is missing"));
    }
    if artist.is_none() {
        errors.push(Problem::file("#ARTIST is missing"));
    }

    let bpm = match headers.get("BPM") {
        None => {
            errors.push(Problem::file("#BPM is missing"));
            None
        }
        Some((value, line)) => match parse_decimal(value) {
            Some(bpm) if bpm > 0.0 => Some(bpm),
            _ => {
                errors.push(Problem::at(
                    line,
                    format!("#BPM {value:?} is not a number above 0"),
                ));
                None
            }
        },
    };

    // `#AUDIO` wins over `#MP3`. With neither, the video's sound is used.
    let audio = headers.text("AUDIO").or_else(|| headers.text("MP3"));
    let video = headers.text("VIDEO");
    if audio.is_none() && video.is_none() {
        errors.push(Problem::file(
            "no audio file: #AUDIO, #MP3 and #VIDEO are all missing",
        ));
    }

    let gap_s = headers.number("GAP", &mut warnings).unwrap_or(0.0) / 1000.0;
    let relative = headers
        .text("RELATIVE")
        .is_some_and(|value| value.eq_ignore_ascii_case("yes"));

    let voices = parse_body(&body, relative, &mut warnings);
    let note_count: usize = voices
        .iter()
        .flat_map(|voice| &voice.lines)
        .map(|line| line.notes.len())
        .sum();
    if note_count == 0 {
        errors.push(Problem::file("the song has no notes"));
    }

    let (Some(title), Some(artist), Some(bpm)) = (title, artist, bpm) else {
        return Err(Rejected { errors, warnings });
    };
    if !errors.is_empty() {
        return Err(Rejected { errors, warnings });
    }

    let mut song = Song {
        version,
        title,
        artist,
        bpm,
        gap_s,
        audio,
        vocals: headers.text("VOCALS"),
        instrumental: headers.text("INSTRUMENTAL"),
        video,
        video_gap_s: headers.number("VIDEOGAP", &mut warnings).unwrap_or(0.0) * to_seconds,
        cover: headers.text("COVER"),
        background: headers.text("BACKGROUND"),
        start_s: headers
            .number("START", &mut warnings)
            .map(|v| v * to_seconds),
        end_s: headers.number("END", &mut warnings).map(|v| v / 1000.0),
        preview_start_s: headers
            .number("PREVIEWSTART", &mut warnings)
            .map(|v| v * to_seconds),
        medley_start_s: None,
        medley_end_s: None,
        year: read_year(&headers, &mut warnings),
        genre: headers.text("GENRE"),
        language: headers.text("LANGUAGE"),
        edition: headers.text("EDITION"),
        tags: headers.text("TAGS"),
        creator: headers.text("CREATOR"),
        voices,
    };

    // The medley is in beats before version 2, so it needs BPM and GAP.
    if version == FormatVersion::V2 {
        song.medley_start_s = headers
            .number("MEDLEYSTART", &mut warnings)
            .map(|ms| ms / 1000.0);
        song.medley_end_s = headers
            .number("MEDLEYEND", &mut warnings)
            .map(|ms| ms / 1000.0);
    } else {
        let start = headers.number("MEDLEYSTARTBEAT", &mut warnings);
        let end = headers.number("MEDLEYENDBEAT", &mut warnings);
        song.medley_start_s = start.map(|beat| beat_to_seconds(&song, beat));
        song.medley_end_s = end.map(|beat| beat_to_seconds(&song, beat));
    }

    if let (Some(start), Some(end)) = (song.start_s, song.end_s)
        && end <= start
    {
        warnings.push(Problem::file(format!(
            "#END ({end:.1} s) is not after #START ({start:.1} s); ignoring #END"
        )));
        song.end_s = None;
    }

    name_voices(&mut song.voices, &headers);

    Ok(Parsed { song, warnings })
}

/// Header values by upper-case key, with the line each came from.
#[derive(Default)]
struct Headers {
    values: HashMap<String, (String, usize)>,
}

impl Headers {
    fn add(&mut self, number: usize, line: &str, warnings: &mut Vec<Problem>) {
        let Some((key, value)) = split_header(line) else {
            warnings.push(Problem::at(
                number,
                format!("header without ':' ignored: {line}"),
            ));
            return;
        };
        // An empty value is the same as no header.
        if value.is_empty() {
            return;
        }
        // Like UltraStar Deluxe, the last one wins.
        if let Some((old, _)) = self.values.get(&key)
            && *old != value
        {
            warnings.push(Problem::at(
                number,
                format!("#{key} appears twice; using {value:?}, not {old:?}"),
            ));
        }
        self.values.insert(key, (value, number));
    }

    fn get(&self, key: &str) -> Option<(&str, usize)> {
        self.values
            .get(key)
            .map(|(value, line)| (value.as_str(), *line))
    }

    fn text(&self, key: &str) -> Option<String> {
        self.get(key).map(|(value, _)| value.to_owned())
    }

    /// A decimal number, with `.` or `,`. Warns and returns `None` if the value
    /// is there but isn't a number.
    fn number(&self, key: &str, warnings: &mut Vec<Problem>) -> Option<f64> {
        let (value, line) = self.get(key)?;
        let number = parse_decimal(value);
        if number.is_none() {
            warnings.push(Problem::at(
                line,
                format!("#{key} {value:?} is not a number; ignored"),
            ));
        }
        number
    }
}

/// `#KEY:VALUE` to (upper-case key, trimmed value). Splits at the first colon,
/// because values such as titles may contain more.
fn split_header(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix('#')?;
    let (key, value) = rest.split_once(':')?;
    Some((key.trim().to_uppercase(), value.trim().to_owned()))
}

/// Parses `312,5` as well as `312.5`.
fn parse_decimal(value: &str) -> Option<f64> {
    let number: f64 = value.trim().replace(',', ".").parse().ok()?;
    number.is_finite().then_some(number)
}

fn read_version(headers: &Headers, warnings: &mut Vec<Problem>) -> FormatVersion {
    let Some((value, line)) = headers.get("VERSION") else {
        return FormatVersion::Unversioned;
    };
    let major = value.split('.').next().unwrap_or("").trim();
    match major {
        "0" => FormatVersion::Unversioned,
        "1" => FormatVersion::V1,
        "2" => FormatVersion::V2,
        _ => {
            warnings.push(Problem::at(
                line,
                format!("unknown #VERSION {value:?}; reading it as version 1"),
            ));
            FormatVersion::V1
        }
    }
}

fn read_year(headers: &Headers, warnings: &mut Vec<Problem>) -> Option<u32> {
    let (value, line) = headers.get("YEAR")?;
    let year = value.parse().ok();
    if year.is_none() {
        warnings.push(Problem::at(
            line,
            format!("#YEAR {value:?} is not a year; ignored"),
        ));
    }
    year
}

/// `#P1` wins over `#DUETSINGERP1`, which only exists for `P1` and `P2`.
fn name_voices(voices: &mut [Voice], headers: &Headers) {
    for voice in voices {
        let number = voice.number;
        voice.name = headers
            .text(&format!("P{number}"))
            .or_else(|| headers.text(&format!("DUETSINGERP{number}")));
    }
}

/// A voice while its lines are being read.
struct VoiceBuilder {
    number: u8,
    lines: Vec<Line>,
    current: Vec<Note>,
    /// `#RELATIVE` offset in beats. Each voice keeps its own.
    rel: i32,
}

impl VoiceBuilder {
    fn new(number: u8) -> Self {
        VoiceBuilder {
            number,
            lines: Vec::new(),
            current: Vec::new(),
            rel: 0,
        }
    }

    /// Ends the current line. A break with no notes before it is dropped.
    fn end_line(&mut self, break_beat: Option<i32>) {
        if !self.current.is_empty() {
            self.lines.push(Line {
                notes: std::mem::take(&mut self.current),
                break_beat,
            });
        }
    }

    fn finish(mut self) -> Voice {
        self.end_line(None);
        Voice {
            number: self.number,
            name: None,
            lines: self.lines,
        }
    }
}

fn parse_body(body: &[(usize, &str)], relative: bool, warnings: &mut Vec<Problem>) -> Vec<Voice> {
    // Notes before any `P` line belong to P1.
    let mut voices = vec![VoiceBuilder::new(1)];
    let mut current = 0;

    for &(number, line) in body {
        let line = line.trim_start();
        let mut chars = line.chars();
        let Some(first) = chars.next() else {
            continue;
        };
        let rest = chars.as_str();

        match first {
            '-' => {
                let numbers: Vec<&str> = rest.split_whitespace().collect();
                let first_number = numbers.first().and_then(|n| n.parse::<i32>().ok());
                let second_number = numbers.get(1).and_then(|n| n.parse::<i32>().ok());
                let voice = &mut voices[current];
                if relative {
                    // `- a b`: the break is at rel + a, then rel grows by b.
                    // This follows UltraStar Deluxe: rel starts at 0, and
                    // GAP applies as usual.
                    let Some(at) = first_number else {
                        warnings.push(Problem::at(number, "line break without a beat; skipped"));
                        continue;
                    };
                    let offset = second_number.unwrap_or_else(|| {
                        warnings.push(Problem::at(
                            number,
                            "relative line break without its second number; using the first",
                        ));
                        at
                    });
                    let break_beat = voice.rel + at;
                    voice.end_line(Some(break_beat));
                    voice.rel += offset;
                } else {
                    // A second number from old files is ignored.
                    voice.end_line(first_number);
                }
            }
            'P' if parse_voice_number(rest).is_some() => {
                let voice_number = parse_voice_number(rest).unwrap_or(1);
                if voice_number == 0 {
                    warnings.push(Problem::at(number, "P0 is not a voice; reading it as P1"));
                }
                let voice_number = voice_number.max(1);
                current = match voices.iter().position(|v| v.number == voice_number) {
                    Some(index) => index,
                    None => {
                        voices.push(VoiceBuilder::new(voice_number));
                        voices.len() - 1
                    }
                };
            }
            _ => match parse_note(first, rest) {
                Some((mut note, known_kind)) => {
                    if !known_kind {
                        warnings.push(Problem::at(
                            number,
                            format!("unknown note type {first:?}; read as freestyle"),
                        ));
                    }
                    let voice = &mut voices[current];
                    if relative {
                        note.start_beat += voice.rel;
                    }
                    note.source_line = number;
                    voice.current.push(note);
                }
                None => {
                    warnings.push(Problem::at(
                        number,
                        format!("line not understood; skipped: {}", line.trim_end()),
                    ));
                }
            },
        }
    }

    let mut voices: Vec<Voice> = voices.into_iter().map(VoiceBuilder::finish).collect();
    // Drop voices without notes, such as the P1 we assumed for a file whose
    // notes are all under `P2`.
    voices.retain(|voice| !voice.lines.is_empty());
    voices.sort_by_key(|voice| voice.number);

    for voice in &voices {
        warn_if_out_of_order(voice, warnings);
    }
    voices
}

/// `P1`, `P 2`, `P10` → the number. Anything else → `None`.
fn parse_voice_number(rest: &str) -> Option<u8> {
    rest.trim().parse().ok()
}

/// `: 0 4 7 Hel` → a note. Returns whether the type was a known one; an
/// unknown type is read as freestyle, as the format allows.
fn parse_note(kind_char: char, rest: &str) -> Option<(Note, bool)> {
    let (kind, known) = match kind_char {
        ':' => (NoteKind::Normal, true),
        '*' => (NoteKind::Golden, true),
        'F' => (NoteKind::Freestyle, true),
        'R' => (NoteKind::Rap, true),
        'G' => (NoteKind::GoldenRap, true),
        _ => (NoteKind::Freestyle, false),
    };

    // Three numbers separated by whitespace. Exactly one separator after the
    // pitch; everything after it is the syllable, spaces and all.
    let mut rest = rest;
    let mut numbers = [0i32; 3];
    for slot in &mut numbers {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        *slot = rest[..end].parse().ok()?;
        rest = &rest[end..];
    }
    let text = rest
        .chars()
        .next()
        .map_or(rest, |separator| &rest[separator.len_utf8()..]);

    let [start_beat, length, pitch] = numbers;
    let note = Note {
        kind,
        start_beat,
        length,
        pitch,
        text: text.to_owned(),
        source_line: 0,
    };
    Some((note, known))
}

/// Notes must come in order. Report the first one that doesn't, once per voice.
fn warn_if_out_of_order(voice: &Voice, warnings: &mut Vec<Problem>) {
    let mut previous_start = i32::MIN;
    for note in voice.lines.iter().flat_map(|line| &line.notes) {
        if note.start_beat < previous_start {
            warnings.push(Problem::at(
                note.source_line,
                format!(
                    "note at beat {} comes before the one above it (P{})",
                    note.start_beat, voice.number
                ),
            ));
            return;
        }
        previous_start = note.start_beat;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADERS: &str = "#TITLE:Test Song\n#ARTIST:Test Artist\n#MP3:song.mp3\n#BPM:300\n";

    fn parse_ok(text: &str) -> Parsed {
        match parse(text.as_bytes()) {
            Ok(parsed) => parsed,
            Err(rejected) => panic!("rejected: {rejected}"),
        }
    }

    fn with_body(body: &str) -> Parsed {
        parse_ok(&format!("{HEADERS}{body}"))
    }

    fn all_notes(song: &Song) -> Vec<&Note> {
        song.voices
            .iter()
            .flat_map(|v| &v.lines)
            .flat_map(|l| &l.notes)
            .collect()
    }

    fn rejection(text: &str) -> Vec<String> {
        match parse(text.as_bytes()) {
            Ok(_) => panic!("should have been rejected"),
            Err(rejected) => rejected.errors.into_iter().map(|p| p.message).collect(),
        }
    }

    #[test]
    fn a_simple_song() {
        let parsed = with_body(
            ": 0 4 7 Hel\n* 4 8 9 lo\n- 14\nF 16 4 0 (hey)\nR 20 4 0 yo\nG 24 4 0 yeah\nE\n",
        );
        let song = &parsed.song;
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(song.title, "Test Song");
        assert_eq!(song.artist, "Test Artist");
        assert_eq!(song.audio.as_deref(), Some("song.mp3"));
        assert_eq!(song.version, FormatVersion::Unversioned);
        assert_eq!(song.voices.len(), 1);

        let lines = &song.voices[0].lines;
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].break_beat, Some(14));
        assert_eq!(lines[1].break_beat, None);

        let kinds: Vec<NoteKind> = all_notes(song).iter().map(|n| n.kind).collect();
        use NoteKind::*;
        assert_eq!(kinds, vec![Normal, Golden, Freestyle, Rap, GoldenRap]);

        let first = &lines[0].notes[0];
        assert_eq!((first.start_beat, first.length, first.pitch), (0, 4, 7));
        assert_eq!(first.text, "Hel");
        assert_eq!(first.source_line, 5);
    }

    #[test]
    fn spaces_in_syllables_are_kept() {
        let parsed = with_body(": 0 4 0 Hello \n: 4 4 0  World\n: 8 4 -2 ~\n: 12 4 0 \n");
        let texts: Vec<&str> = all_notes(&parsed.song)
            .iter()
            .map(|n| n.text.as_str())
            .collect();
        assert_eq!(texts, vec!["Hello ", " World", "~", ""]);
        assert_eq!(all_notes(&parsed.song)[2].pitch, -2);
    }

    #[test]
    fn tabs_and_extra_spaces_between_numbers() {
        let parsed = with_body(":\t0\t4  5 la\n:  8   4   5   la\n");
        let notes = all_notes(&parsed.song);
        assert_eq!((notes[0].start_beat, notes[0].pitch), (0, 5));
        assert_eq!(notes[0].text, "la");
        assert_eq!(notes[1].start_beat, 8);
        // One separator after the pitch, then the text, spaces included.
        assert_eq!(notes[1].text, "  la");
    }

    #[test]
    fn header_keys_ignore_case_and_whitespace() {
        let parsed = parse_ok("#title : Mixed\n# Artist:A\n#mp3:x.mp3\n#Bpm:200\n: 0 1 0 a\n");
        assert_eq!(parsed.song.title, "Mixed");
        assert_eq!(parsed.song.artist, "A");
    }

    #[test]
    fn colons_inside_header_values() {
        let parsed = parse_ok("#TITLE:Re: Union\n#ARTIST:A\n#MP3:a.mp3\n#BPM:200\n: 0 1 0 a\n");
        assert_eq!(parsed.song.title, "Re: Union");
    }

    #[test]
    fn decimal_commas() {
        let parsed = parse_ok(&format!(
            "{}#BPM:312,5\n#GAP:1234,5\n#VIDEOGAP:-0,5\n: 0 1 0 a\n",
            HEADERS.replace("#BPM:300\n", "")
        ));
        assert_eq!(parsed.song.bpm, 312.5);
        assert!((parsed.song.gap_s - 1.2345).abs() < 1e-12);
        assert_eq!(parsed.song.video_gap_s, -0.5);
    }

    #[test]
    fn audio_wins_over_mp3() {
        let parsed = with_body("#AUDIO:song.ogg\n: 0 1 0 a\n");
        assert_eq!(parsed.song.audio.as_deref(), Some("song.ogg"));
    }

    #[test]
    fn video_alone_can_supply_the_sound() {
        let parsed = parse_ok("#TITLE:T\n#ARTIST:A\n#BPM:200\n#VIDEO:v.mp4\n: 0 1 0 a\n");
        assert_eq!(parsed.song.audio, None);
        assert_eq!(parsed.song.video.as_deref(), Some("v.mp4"));
    }

    #[test]
    fn required_headers_are_reported_together() {
        let errors = rejection(": 0 1 0 a\n");
        assert_eq!(
            errors,
            vec![
                "#TITLE is missing",
                "#ARTIST is missing",
                "#BPM is missing",
                "no audio file: #AUDIO, #MP3 and #VIDEO are all missing",
            ]
        );
    }

    #[test]
    fn bad_bpm_is_rejected() {
        let errors = rejection(&HEADERS.replace("#BPM:300", "#BPM:fast"));
        assert!(errors[0].contains("#BPM"), "{errors:?}");
        let errors = rejection(&format!(
            "{}: 0 1 0 a\n",
            HEADERS.replace("#BPM:300", "#BPM:0")
        ));
        assert!(errors[0].contains("#BPM"), "{errors:?}");
    }

    #[test]
    fn a_song_without_notes_is_rejected() {
        assert_eq!(
            rejection(&format!("{HEADERS}E\n")),
            vec!["the song has no notes"]
        );
    }

    #[test]
    fn empty_header_value_means_absent() {
        let errors = rejection("#TITLE:\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n: 0 1 0 a\n");
        assert_eq!(errors, vec!["#TITLE is missing"]);
    }

    #[test]
    fn duplicate_header_last_wins_with_a_warning() {
        let parsed = with_body("#TITLE:Second\n: 0 1 0 a\n");
        assert_eq!(parsed.song.title, "Second");
        assert_eq!(parsed.warnings.len(), 1);
        assert_eq!(parsed.warnings[0].line, Some(5));
    }

    #[test]
    fn crlf_blank_lines_and_text_after_end() {
        let text = "#TITLE:T\r\n#ARTIST:A\r\n#MP3:a.mp3\r\n#BPM:300\r\n\r\n  \r\n\
                    : 0 1 0 a \r\n- 2\r\n: 3 1 0 b\r\nE\r\ngarbage here\r\n: 99 1 0 x\r\n";
        let parsed = parse_ok(text);
        let notes = all_notes(&parsed.song);
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].text, "a ");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn old_mac_line_endings() {
        let parsed = parse_ok(&format!("{HEADERS}: 0 1 0 a\n- 2\n: 3 1 0 b\n").replace('\n', "\r"));
        assert_eq!(parsed.song.voices[0].lines.len(), 2);
    }

    #[test]
    fn missing_end_marker_is_fine() {
        let parsed = with_body(": 0 1 0 a\n");
        assert!(parsed.warnings.is_empty());
    }

    #[test]
    fn utf8_bom_before_first_header() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(format!("{HEADERS}: 0 1 0 ä\n").as_bytes());
        let parsed = parse(&bytes).expect("parses");
        assert_eq!(parsed.song.title, "Test Song");
    }

    #[test]
    fn cp1252_song() {
        let mut bytes = HEADERS.replace("Test Song", "M").into_bytes();
        bytes.extend_from_slice(b": 0 1 0 \xFC\n"); // ü
        let parsed = parse(&bytes).expect("parses");
        assert_eq!(all_notes(&parsed.song)[0].text, "ü");
        assert_eq!(parsed.warnings.len(), 1);
    }

    #[test]
    fn duet() {
        let parsed = with_body(
            "#P1:Anna\n#DUETSINGERP2:Ben\n#DUETSINGERP1:ignored\nP1\n: 0 2 0 a\n- 3\n: 4 2 0 b\nP2\n: 10 2 5 c\nP1\n: 20 2 0 d\nE\n",
        );
        let song = &parsed.song;
        assert!(song.is_duet());
        assert_eq!(song.voices[0].number, 1);
        assert_eq!(song.voices[0].name.as_deref(), Some("Anna"));
        assert_eq!(song.voices[1].name.as_deref(), Some("Ben"));
        // P1 continues its line after P2 is done: a voice change is no break.
        assert_eq!(song.voices[0].lines.len(), 2);
        assert_eq!(song.voices[0].lines[1].notes.len(), 2);
        assert_eq!(song.voices[1].lines[0].notes[0].pitch, 5);
    }

    #[test]
    fn relative_timing() {
        // The break sits at rel + first number; rel then grows by the second.
        let parsed = with_body(
            "#RELATIVE:yes\n: 0 4 0 a\n: 4 4 0 b\n- 10 12\n: 0 4 0 c\n- 6 8\n: 2 4 0 d\n",
        );
        let song = &parsed.song;
        let starts: Vec<i32> = all_notes(song).iter().map(|n| n.start_beat).collect();
        assert_eq!(starts, vec![0, 4, 12, 22]);
        let breaks: Vec<Option<i32>> = song.voices[0].lines.iter().map(|l| l.break_beat).collect();
        assert_eq!(breaks, vec![Some(10), Some(18), None]);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    }

    #[test]
    fn relative_is_case_insensitive_and_off_by_default() {
        let relative = with_body("#RELATIVE:YES\n: 0 1 0 a\n- 2 5\n: 0 1 0 b\n");
        assert_eq!(all_notes(&relative.song)[1].start_beat, 5);
        let absolute = with_body(": 0 1 0 a\n- 2 5\n: 6 1 0 b\n");
        assert_eq!(all_notes(&absolute.song)[1].start_beat, 6);
        assert_eq!(absolute.song.voices[0].lines[0].break_beat, Some(2));
    }

    #[test]
    fn start_seconds_end_milliseconds() {
        let parsed = with_body("#START:12,5\n#END:95000\n#PREVIEWSTART:40\n: 0 1 0 a\n");
        assert_eq!(parsed.song.start_s, Some(12.5));
        assert_eq!(parsed.song.end_s, Some(95.0));
        assert_eq!(parsed.song.preview_start_s, Some(40.0));
    }

    #[test]
    fn end_before_start_is_ignored() {
        let parsed = with_body("#START:60\n#END:30000\n: 0 1 0 a\n");
        assert_eq!(parsed.song.end_s, None);
        assert_eq!(parsed.warnings.len(), 1);
    }

    #[test]
    fn medley_beats_become_seconds() {
        // BPM 300 is 0.05 s per beat; GAP 1000 ms.
        let parsed = with_body("#GAP:1000\n#MEDLEYSTARTBEAT:200\n#MEDLEYENDBEAT:400\n: 0 1 0 a\n");
        assert_eq!(parsed.song.medley_start_s, Some(11.0));
        assert_eq!(parsed.song.medley_end_s, Some(21.0));
    }

    #[test]
    fn version_2_uses_milliseconds() {
        let parsed = with_body(
            "#VERSION:2.0.0\n#AUDIO:a.ogg\n#VIDEOGAP:-1500\n#START:12000\n#PREVIEWSTART:30000\n#MEDLEYSTART:45000\n: 0 1 0 a\n",
        );
        let song = &parsed.song;
        assert_eq!(song.version, FormatVersion::V2);
        assert_eq!(song.video_gap_s, -1.5);
        assert_eq!(song.start_s, Some(12.0));
        assert_eq!(song.preview_start_s, Some(30.0));
        assert_eq!(song.medley_start_s, Some(45.0));
    }

    #[test]
    fn version_1_keeps_seconds() {
        let parsed = with_body("#VERSION:1.0.0\n#VIDEOGAP:1,5\n#START:12\n: 0 1 0 a\n");
        assert_eq!(parsed.song.version, FormatVersion::V1);
        assert_eq!(parsed.song.video_gap_s, 1.5);
        assert_eq!(parsed.song.start_s, Some(12.0));
    }

    #[test]
    fn unknown_note_type_becomes_freestyle() {
        let parsed = with_body(": 0 1 0 a\nX 2 1 0 b\n");
        assert_eq!(all_notes(&parsed.song)[1].kind, NoteKind::Freestyle);
        assert_eq!(parsed.warnings[0].line, Some(6));
    }

    #[test]
    fn broken_lines_are_skipped_with_their_line_number() {
        let parsed = with_body(": 0 1 0 a\n: two 1 0 b\nhello\n: 4 1 0 c\n");
        assert_eq!(all_notes(&parsed.song).len(), 2);
        let lines: Vec<Option<usize>> = parsed.warnings.iter().map(|w| w.line).collect();
        assert_eq!(lines, vec![Some(6), Some(7)]);
    }

    #[test]
    fn notes_out_of_order_warn() {
        let parsed = with_body(": 10 1 0 a\n: 4 1 0 b\n");
        assert_eq!(parsed.warnings.len(), 1);
        assert_eq!(parsed.warnings[0].line, Some(6));
    }

    #[test]
    fn bad_optional_numbers_warn_but_play() {
        let parsed = with_body("#GAP:soon\n#YEAR:nineties\n: 0 1 0 a\n");
        assert_eq!(parsed.song.gap_s, 0.0);
        assert_eq!(parsed.song.year, None);
        assert_eq!(parsed.warnings.len(), 2);
    }

    #[test]
    fn leading_and_empty_breaks_are_dropped() {
        let parsed = with_body("- 0\n: 1 1 0 a\n- 3\n- 4\n: 5 1 0 b\n");
        assert_eq!(parsed.song.voices[0].lines.len(), 2);
    }

    #[test]
    fn readme_is_not_a_song() {
        assert!(!looks_like_ultrastar(b"Links:\nhttps://example.com\n"));
        assert!(looks_like_ultrastar(HEADERS.as_bytes()));
    }
}
