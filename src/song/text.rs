//! Turning the raw bytes of a song file into lines of text. SPEC section 4,
//! "Things real files do".

use encoding_rs::{Encoding, UTF_8, WINDOWS_1250, WINDOWS_1252};

use super::Problem;

/// Decodes a song file. Order: a byte order mark, then `#ENCODING`, then
/// UTF-8, then CP1252 (the most common encoding of old songs).
///
/// Returns the text and, if we had to guess, a warning saying so.
pub fn decode(bytes: &[u8]) -> (String, Option<Problem>) {
    if let Some((encoding, bom_len)) = Encoding::for_bom(bytes) {
        let (text, _) = encoding.decode_without_bom_handling(&bytes[bom_len..]);
        return (text.into_owned(), None);
    }

    let mut warning = None;
    if let Some((label, line)) = find_encoding_header(bytes) {
        match encoding_for_label(&label) {
            Some(encoding) => {
                let (text, had_errors) = encoding.decode_without_bom_handling(bytes);
                if !had_errors {
                    return (text.into_owned(), None);
                }
                warning = Some(Problem::at(
                    line,
                    format!("#ENCODING says {label}, but the file is not; guessing instead"),
                ));
            }
            None => {
                warning = Some(Problem::at(
                    line,
                    format!("unknown #ENCODING {label:?}; guessing instead"),
                ));
            }
        }
    }

    match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_owned(), warning),
        Err(_) => {
            let (text, _) = WINDOWS_1252.decode_without_bom_handling(bytes);
            let guess = Problem::file(
                "the file is not UTF-8; read it as CP1252, so some letters may be wrong",
            );
            (text.into_owned(), warning.or(Some(guess)))
        }
    }
}

/// Looks for `#ENCODING:` before decoding. Every encoding we accept writes
/// ASCII the same way, so searching the raw bytes is safe.
fn find_encoding_header(bytes: &[u8]) -> Option<(String, usize)> {
    for (index, raw_line) in bytes.split(|&b| b == b'\n').enumerate() {
        let line = String::from_utf8_lossy(raw_line);
        let line = line.trim();
        let Some(rest) = line.strip_prefix('#') else {
            continue;
        };
        let Some((key, value)) = rest.split_once(':') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("ENCODING") {
            let value = value.trim();
            if value.is_empty() || value.eq_ignore_ascii_case("auto") {
                return None;
            }
            return Some((value.to_owned(), index + 1));
        }
    }
    None
}

fn encoding_for_label(label: &str) -> Option<&'static Encoding> {
    let lower = label.to_ascii_lowercase();
    match lower.as_str() {
        "utf8" | "utf-8" => Some(UTF_8),
        "cp1252" | "windows-1252" => Some(WINDOWS_1252),
        "cp1250" | "windows-1250" => Some(WINDOWS_1250),
        // Anything else a browser would understand, such as "iso-8859-1".
        _ => Encoding::for_label(lower.as_bytes()),
    }
}

/// Splits text at CR, LF or CRLF. Returns (1-based line number, line).
/// Nothing else is trimmed: trailing spaces can belong to a syllable.
pub fn split_lines(text: &str) -> Vec<(usize, &str)> {
    let mut lines = Vec::new();
    let mut rest = text;
    let mut number = 1;
    while !rest.is_empty() {
        match rest.find(['\r', '\n']) {
            Some(end) => {
                lines.push((number, &rest[..end]));
                let skip = if rest[end..].starts_with("\r\n") {
                    2
                } else {
                    1
                };
                rest = &rest[end + skip..];
            }
            None => {
                lines.push((number, rest));
                rest = "";
            }
        }
        number += 1;
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_without_bom() {
        let (text, warning) = decode("#TITLE:Über".as_bytes());
        assert_eq!(text, "#TITLE:Über");
        assert_eq!(warning, None);
    }

    #[test]
    fn utf8_bom_is_removed() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("#TITLE:Über".as_bytes());
        assert_eq!(decode(&bytes).0, "#TITLE:Über");
    }

    #[test]
    fn utf16_bom_is_understood() {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "#TITLE:Ä".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode(&bytes).0, "#TITLE:Ä");
    }

    #[test]
    fn cp1252_is_the_fallback() {
        // "Über" in CP1252: Ü is 0xDC.
        let (text, warning) = decode(b"#TITLE:\xDCber");
        assert_eq!(text, "#TITLE:Über");
        assert!(warning.is_some());
    }

    #[test]
    fn encoding_header_is_used() {
        // "Łódź" in CP1250.
        let (text, warning) = decode(b"#ENCODING:CP1250\n#TITLE:\xA3\xF3d\x9F");
        assert_eq!(text, "#ENCODING:CP1250\n#TITLE:Łódź");
        assert_eq!(warning, None);
    }

    #[test]
    fn unknown_encoding_header_warns_and_guesses() {
        let (text, warning) = decode(b"#ENCODING:klingon\n#TITLE:x");
        assert_eq!(text, "#ENCODING:klingon\n#TITLE:x");
        assert_eq!(warning.and_then(|p| p.line), Some(1));
    }

    #[test]
    fn all_line_endings() {
        let lines = split_lines("a\r\nb\rc\nd\n\ne ");
        assert_eq!(
            lines,
            vec![(1, "a"), (2, "b"), (3, "c"), (4, "d"), (5, ""), (6, "e ")]
        );
    }
}
