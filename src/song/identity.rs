//! A song's identity: a hash of its notes only (SPEC section 9), so scores
//! stay with a song when its folder is renamed or its headers corrected.
//! Pure.

use super::{NoteKind, Song};

/// 64-bit FNV-1a, written out: Rust's own hasher may change between
/// versions, and this must give the same answer forever.
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn number(&mut self, n: i32) {
        self.bytes(&n.to_le_bytes());
    }
}

/// Sixteen hex digits from every voice's notes and line breaks: kind, beat,
/// length, pitch and syllable.
pub fn identity(song: &Song) -> String {
    let mut h = Fnv::new();
    for voice in &song.voices {
        h.bytes(b"P");
        h.number(i32::from(voice.number));
        for line in &voice.lines {
            for note in &line.notes {
                let kind = match note.kind {
                    NoteKind::Normal => b':',
                    NoteKind::Golden => b'*',
                    NoteKind::Freestyle => b'F',
                    NoteKind::Rap => b'R',
                    NoteKind::GoldenRap => b'G',
                };
                h.bytes(&[kind]);
                h.number(note.start_beat);
                h.number(note.length);
                h.number(note.pitch);
                h.bytes(note.text.as_bytes());
                h.bytes(&[0]);
            }
            h.bytes(b"-");
            h.number(line.break_beat.unwrap_or(i32::MIN));
        }
    }
    format!("{:016x}", h.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::parse;

    const NOTES: &str = ": 0 4 0 Hel\n: 4 4 2 lo\n- 10\n* 12 4 4 world\nE\n";

    fn id(headers: &str, body: &str) -> String {
        let text = format!("{headers}{body}");
        identity(&parse(text.as_bytes()).expect("parses").song)
    }

    #[test]
    fn headers_dont_change_it_notes_do() {
        let a = id(
            "#TITLE:Song\n#ARTIST:Someone\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n",
            NOTES,
        );
        let b = id(
            "#TITLE:Song (fixed)\n#ARTIST:Some One\n#BPM:300\n#GAP:1200\n#MP3:x.mp3\n",
            NOTES,
        );
        assert_eq!(a, b);
        assert_eq!(a.len(), 16);
        let changed = NOTES.replace("world", "World");
        assert_ne!(
            a,
            id(
                "#TITLE:Song\n#ARTIST:Someone\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n",
                &changed
            )
        );
        let moved = NOTES.replace("* 12", "* 13");
        assert_ne!(
            a,
            id(
                "#TITLE:Song\n#ARTIST:Someone\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n",
                &moved
            )
        );
    }

    #[test]
    fn the_hash_itself_never_changes() {
        let mut h = Fnv::new();
        h.bytes(b"a");
        assert_eq!(h.0, 0xaf63_dc4c_8601_ec8c);
    }
}
