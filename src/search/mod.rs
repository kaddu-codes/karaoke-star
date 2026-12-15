//! Searching and sorting songs. SPEC section 9. Pure: strings in, strings
//! and orderings out.
//!
//! Everything is compared in a folded form: lower case, no accents, no
//! apostrophes, other punctuation as spaces. "Über" folds to "uber", and
//! "Don’t" to "dont". Other scripts also get a romanised form, so Latin
//! letters find them, except Japanese with kanji (see `romanised`).

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Lower case, accents removed, apostrophes dropped, other punctuation and
/// runs of spaces turned into one space.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = true;
    for c in text.nfd() {
        if is_combining_mark(c) || is_apostrophe(c) {
            continue;
        }
        if c.is_alphanumeric() {
            for lower in c.to_lowercase() {
                out.push(lower);
            }
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    // ß has no accent to strip, but people type "ss".
    let out = out.replace('ß', "ss");
    out.trim_end().to_owned()
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '’' | '‘' | '`' | '´')
}

fn is_han(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}

fn is_kana(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F)
}

fn is_hangul(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF)
}

fn is_cyrillic(c: char) -> bool {
    matches!(c as u32, 0x0400..=0x052F)
}

/// A Latin-letter form of text in another script, for searching. `None`
/// when the text is Latin already, or has kanji: `any_ascii` reads kanji as
/// Chinese ("夜の灯台" would become "yenodengtai"), so for those a reading
/// from elsewhere is used instead (`reading_from_folder`).
pub fn romanised(text: &str) -> Option<String> {
    if text.chars().any(is_han) {
        return None;
    }
    let other = text
        .chars()
        .any(|c| is_kana(c) || is_hangul(c) || is_cyrillic(c));
    if !other {
        return None;
    }
    Some(fold(&any_ascii::any_ascii(text)))
}

/// A reading for a title with kanji, if the song's folder name gives one in
/// brackets: "Aoi Minato - 夜の灯台 (Yoru no Todai)". Only Latin text counts.
pub fn reading_from_folder(folder: &str, title: &str) -> Option<String> {
    if !title.chars().any(is_han) {
        return None;
    }
    let open = folder.rfind(['(', '['])?;
    let inner = folder[open + 1..].trim_end_matches([')', ']', ' ']);
    let latin = !inner.is_empty()
        && inner
            .chars()
            .all(|c| c.is_ascii() || c.is_whitespace() || c.is_alphabetic() && c < '\u{0250}');
    latin.then(|| inner.trim().to_owned())
}

/// The letter section a title sorts into. In this order: digits and
/// symbols, A to Z, then Japanese, Korean and Cyrillic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Symbol,
    Letter(char),
    Japanese,
    Korean,
    Cyrillic,
}

impl Section {
    /// What the song list shows for it.
    pub fn label(self) -> String {
        match self {
            Section::Symbol => "#".to_owned(),
            Section::Letter(c) => c.to_string(),
            Section::Japanese => "あ".to_owned(),
            Section::Korean => "한".to_owned(),
            Section::Cyrillic => "Я".to_owned(),
        }
    }

    /// Every section in order, for the A to Z strip.
    pub fn all() -> Vec<Section> {
        let mut all = vec![Section::Symbol];
        all.extend(('A'..='Z').map(Section::Letter));
        all.extend([Section::Japanese, Section::Korean, Section::Cyrillic]);
        all
    }
}

/// How a song sorts: its section, then the folded title without a leading
/// article. Japanese sorts by its reading when it has one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SortKey {
    pub section: Section,
    pub key: String,
}

/// "The", "A" and "An" don't count when sorting (SPEC section 8).
fn without_article(title: &str) -> &str {
    for article in ["the ", "a ", "an "] {
        if title.len() > article.len()
            && title.is_char_boundary(article.len())
            && title[..article.len()].eq_ignore_ascii_case(article)
        {
            return title[article.len()..].trim_start();
        }
    }
    title
}

pub fn sort_key(title: &str, reading: Option<&str>) -> SortKey {
    // Leading punctuation, as in "…Baby One More Time", doesn't count.
    let trimmed = title.trim_start_matches(|c: char| !c.is_alphanumeric());
    let stripped = without_article(trimmed);
    let first = stripped.chars().next().unwrap_or(' ');
    let section = if is_kana(first) || is_han(first) {
        Section::Japanese
    } else if is_hangul(first) {
        Section::Korean
    } else if is_cyrillic(first) {
        Section::Cyrillic
    } else {
        match fold(&first.to_string()).chars().next() {
            Some(c) if c.is_ascii_lowercase() => Section::Letter(c.to_ascii_uppercase()),
            _ => Section::Symbol,
        }
    };
    let key = match (section, reading) {
        (Section::Japanese, Some(reading)) => fold(reading),
        // Kana alone romanises well, so it sorts among the readings.
        // Kanji without a reading sorts by Unicode order, after them.
        (Section::Japanese, None) => romanised(stripped).unwrap_or_else(|| fold(stripped)),
        _ => fold(stripped),
    };
    SortKey { section, key }
}

/// A song's text, folded once, for matching queries against.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Searchable {
    pub title: String,
    pub artist: String,
    /// Year, genre, language, edition, tags and "duet".
    pub rest: String,
}

/// The fields a song is searched by.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fields<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub reading: Option<&'a str>,
    pub year: Option<u32>,
    pub genre: Option<&'a str>,
    pub language: Option<&'a str>,
    pub edition: Option<&'a str>,
    pub tags: Option<&'a str>,
    pub duet: bool,
}

/// Folds a text and adds its romanised form.
fn with_romanised(text: &str, reading: Option<&str>) -> String {
    let mut out = fold(text);
    for extra in [romanised(text), reading.map(fold)].into_iter().flatten() {
        out.push(' ');
        out.push_str(&extra);
    }
    out
}

impl Searchable {
    pub fn new(fields: Fields) -> Searchable {
        let year = fields.year.map(|y| y.to_string());
        let rest: Vec<&str> = [
            year.as_deref(),
            fields.genre,
            fields.language,
            fields.edition,
            fields.tags,
            fields.duet.then_some("duet"),
        ]
        .into_iter()
        .flatten()
        .collect();
        Searchable {
            title: with_romanised(fields.title, fields.reading),
            artist: with_romanised(fields.artist, None),
            rest: with_romanised(&rest.join(" "), None),
        }
    }
}

/// The words of a query, folded. Empty for an empty query.
pub fn words(query: &str) -> Vec<String> {
    fold(query)
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Which list a match shows in: title matches first, then artist, then the
/// rest (SPEC section 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Title,
    Artist,
    Other,
}

/// Whether a song matches: every word must appear somewhere. It shows
/// under Title if the title has every word, under Artist if the artist has
/// them, and otherwise under Other.
pub fn matches(words: &[String], song: &Searchable) -> Option<Group> {
    let all_in = |text: &str| words.iter().all(|w| text.contains(w.as_str()));
    if all_in(&song.title) {
        return Some(Group::Title);
    }
    if all_in(&song.artist) {
        return Some(Group::Artist);
    }
    let anywhere = words.iter().all(|w| {
        song.title.contains(w.as_str())
            || song.artist.contains(w.as_str())
            || song.rest.contains(w.as_str())
    });
    anywhere.then_some(Group::Other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str) -> Searchable {
        Searchable::new(Fields {
            title,
            artist,
            ..Fields::default()
        })
    }

    #[test]
    fn folding_ignores_case_accents_and_apostrophes() {
        assert_eq!(fold("Über"), "uber");
        assert_eq!(fold("Don’t Stop Believin’"), "dont stop believin");
        assert_eq!(fold("Céline Dion"), "celine dion");
        assert_eq!(fold("Måneskin"), "maneskin");
        assert_eq!(fold("Oops!… I Did It Again"), "oops i did it again");
        assert_eq!(fold("Straße"), "strasse");
        assert_eq!(fold("  m+f  "), "m f");
    }

    #[test]
    fn other_scripts_get_a_latin_form_but_kanji_does_not() {
        assert_eq!(
            romanised("Ночной трамвай").as_deref(),
            Some("nochnoy tramvay")
        );
        assert!(romanised("사랑해").is_some());
        assert!(romanised("さくら").is_some());
        assert_eq!(romanised("夜の灯台"), None);
        assert_eq!(romanised("Dancing Queen"), None);
    }

    #[test]
    fn a_reading_comes_from_brackets_in_the_folder_name() {
        let folder = "Aoi Minato - 夜の灯台 (Yoru no Todai)";
        assert_eq!(
            reading_from_folder(folder, "夜の灯台").as_deref(),
            Some("Yoru no Todai")
        );
        assert_eq!(
            reading_from_folder("Aoi Minato - 夜の灯台", "夜の灯台"),
            None
        );
        // Only for kanji titles.
        assert_eq!(reading_from_folder("ABBA - SOS (Live)", "SOS"), None);
        let found = song_with_reading("夜の灯台", "Yoru no Todai");
        assert_eq!(matches(&words("todai"), &found), Some(Group::Title));
    }

    fn song_with_reading(title: &str, reading: &str) -> Searchable {
        Searchable::new(Fields {
            title,
            artist: "Aoi Minato",
            reading: Some(reading),
            ..Fields::default()
        })
    }

    #[test]
    fn sections_follow_the_spec_order() {
        assert_eq!(
            sort_key("The Final Countdown", None).section,
            Section::Letter('F')
        );
        assert_eq!(
            sort_key("A Kind of Magic", None).section,
            Section::Letter('K')
        );
        assert_eq!(sort_key("An Angel", None).section, Section::Letter('A'));
        // "A" alone is a title, not an article.
        assert_eq!(sort_key("A", None).section, Section::Letter('A'));
        assert_eq!(sort_key("99 Luftballons", None).section, Section::Symbol);
        assert_eq!(
            sort_key("…Baby One More Time", None).section,
            Section::Letter('B')
        );
        assert_eq!(
            sort_key("Über den Wolken", None).section,
            Section::Letter('U')
        );
        assert_eq!(sort_key("夜の灯台", None).section, Section::Japanese);
        assert_eq!(sort_key("사랑해", None).section, Section::Korean);
        assert_eq!(sort_key("Ночной трамвай", None).section, Section::Cyrillic);
        let order: Vec<Section> = Section::all();
        assert_eq!(order.first(), Some(&Section::Symbol));
        assert_eq!(order.last(), Some(&Section::Cyrillic));
        assert!(Section::Letter('Z') < Section::Japanese);
    }

    #[test]
    fn titles_sort_without_articles_and_case() {
        let mut titles = [
            "the winner takes it all",
            "Africa",
            "The Bad Touch",
            "99 Red Balloons",
            "Ärzte",
        ];
        titles.sort_by_key(|t| sort_key(t, None));
        assert_eq!(
            titles,
            [
                "99 Red Balloons",
                "Africa",
                "Ärzte",
                "The Bad Touch",
                "the winner takes it all"
            ]
        );
        // Japanese by reading when it has one.
        let a = sort_key("夜の灯台", Some("Yoru no Todai"));
        let b = sort_key("あいしてる", None);
        assert_eq!(a.section, b.section);
        assert!(b < a, "aishiteru before yoru");
    }

    #[test]
    fn every_word_must_appear_titles_first() {
        let queen = song("Dancing Queen", "ABBA");
        let killer = song("Killer Queen", "Queen");
        let mamma = song("Mamma Mia", "ABBA");
        assert_eq!(matches(&words("queen"), &queen), Some(Group::Title));
        assert_eq!(matches(&words("queen"), &killer), Some(Group::Title));
        assert_eq!(matches(&words("abba"), &mamma), Some(Group::Artist));
        assert_eq!(matches(&words("abba queen"), &queen), Some(Group::Other));
        assert_eq!(matches(&words("abba queen"), &mamma), None);
        assert_eq!(
            matches(&words("uber"), &song("Über den Wolken", "Reinhard Mey")),
            Some(Group::Title)
        );
        assert_eq!(
            matches(&words("dont"), &song("Don’t Stop Me Now", "Queen")),
            Some(Group::Title)
        );
        assert_eq!(
            matches(&words("don't"), &song("Don’t Stop Me Now", "Queen")),
            Some(Group::Title)
        );
    }

    #[test]
    fn year_genre_language_and_duet_are_searched() {
        let duet = Searchable::new(Fields {
            title: "Don’t Go Breaking My Heart",
            artist: "Elton John & Kiki Dee",
            year: Some(1976),
            genre: Some("Pop"),
            language: Some("English"),
            duet: true,
            ..Fields::default()
        });
        for query in ["duet", "1976", "pop english", "elton duet"] {
            assert!(matches(&words(query), &duet).is_some(), "{query}");
        }
        assert_eq!(matches(&words("rock"), &duet), None);
        // Cyrillic by its Latin form.
        let tram = song("Ночной трамвай", "Vera Lisova");
        assert_eq!(matches(&words("tramvay"), &tram), Some(Group::Title));
    }

    #[test]
    fn an_empty_query_has_no_words() {
        assert!(words("  ").is_empty());
        assert_eq!(words("Dancing  QUEEN"), ["dancing", "queen"]);
    }
}
