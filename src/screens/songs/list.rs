//! The song list's contents and grid, without drawing: which songs show
//! under which heading, where each one sits, and where a move goes. Pure.

use crate::library::LibrarySong;
use crate::search::{self, Group as MatchGroup, Searchable, Section, SortKey};
use crate::store::records::SongBest;
use crate::strings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Duets,
    Video,
    /// Not sung yet by any profile.
    Fresh,
}

pub const FILTERS: [Filter; 4] = [Filter::All, Filter::Duets, Filter::Video, Filter::Fresh];

impl Filter {
    pub fn label(self) -> &'static str {
        match self {
            Filter::All => strings::tr(strings::FILTER_ALL),
            Filter::Duets => strings::tr(strings::FILTER_DUETS),
            Filter::Video => strings::tr(strings::FILTER_VIDEO),
            Filter::Fresh => strings::tr(strings::FILTER_FRESH),
        }
    }

    fn passes(self, entry: &Entry) -> bool {
        match self {
            Filter::All => true,
            Filter::Fresh => entry.best.is_none(),
            Filter::Duets => entry.song.duet,
            Filter::Video => entry.song.has_video,
        }
    }
}

/// One song, with what sorting and searching need worked out once.
pub struct Entry {
    pub song: LibrarySong,
    pub search: Searchable,
    pub key: SortKey,
    /// The best anyone sang it, if anyone did.
    pub best: Option<SongBest>,
}

impl Entry {
    pub fn new(song: LibrarySong) -> Entry {
        Entry {
            search: song.searchable(),
            key: song.sort_key(),
            best: None,
            song,
        }
    }
}

/// Sorted by title, as the list shows them.
pub fn entries(songs: Vec<LibrarySong>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = songs.into_iter().map(Entry::new).collect();
    entries.sort_by(|a, b| {
        a.key
            .cmp(&b.key)
            .then_with(|| a.song.artist.cmp(&b.song.artist))
    });
    entries
}

/// A heading and the songs under it (indexes into the entries).
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub heading: Heading,
    pub items: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heading {
    /// Browsing: one group per letter.
    Letter(Section),
    /// Searching: title matches, then artist, then the rest.
    Match(MatchGroup),
}

impl Heading {
    pub fn label(self) -> String {
        match self {
            Heading::Letter(section) => section.label(),
            Heading::Match(MatchGroup::Title) => strings::tr(strings::GROUP_TITLE).to_owned(),
            Heading::Match(MatchGroup::Artist) => strings::tr(strings::GROUP_ARTIST).to_owned(),
            Heading::Match(MatchGroup::Other) => strings::tr(strings::GROUP_OTHER).to_owned(),
        }
    }
}

/// The groups to show for a filter and a query.
pub fn groups(entries: &[Entry], filter: Filter, query: &str) -> Vec<Group> {
    let words = search::words(query);
    let mut groups: Vec<Group> = Vec::new();
    let mut put =
        |heading: Heading, index: usize| match groups.iter_mut().find(|g| g.heading == heading) {
            Some(group) => group.items.push(index),
            None => groups.push(Group {
                heading,
                items: vec![index],
            }),
        };
    for (i, entry) in entries.iter().enumerate() {
        if !filter.passes(entry) {
            continue;
        }
        if words.is_empty() {
            put(Heading::Letter(entry.key.section), i);
        } else if let Some(found) = search::matches(&words, &entry.search) {
            put(Heading::Match(found), i);
        }
    }
    // Entries are sorted, so letters come in order; match groups don't.
    groups.sort_by_key(|g| match g.heading {
        Heading::Letter(section) => (0, Some(section), None),
        Heading::Match(found) => (1, None, Some(found)),
    });
    groups
}

/// Whether adding `extra` to the query still finds a song: the on-screen
/// keyboard dims keys that don't.
pub fn finds_any(entries: &[Entry], filter: Filter, query: &str) -> bool {
    let words = search::words(query);
    entries
        .iter()
        .any(|e| filter.passes(e) && search::matches(&words, &e.search).is_some())
}

/// The grid's measurements for a width (design units).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub columns: usize,
    pub cover: f32,
    pub column_gap: f32,
}

impl Grid {
    /// As many columns of at least `min_cover` as fit, then wider to fill.
    pub fn fit(width: f32, min_cover: f32, column_gap: f32) -> Grid {
        let columns = (((width + column_gap) / (min_cover + column_gap)).floor() as usize).max(1);
        let cover = (width - column_gap * (columns as f32 - 1.0)) / columns as f32;
        Grid {
            columns,
            cover: cover.max(1.0),
            column_gap,
        }
    }

    pub fn x(&self, column: usize) -> f32 {
        column as f32 * (self.cover + self.column_gap)
    }
}

/// Where an item is: which group, which row of the whole list, which
/// column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub group: usize,
    pub row: usize,
    pub column: usize,
}

/// Every item's spot, in list order. Each group starts a new row.
pub fn spots(groups: &[Group], columns: usize) -> Vec<Spot> {
    let columns = columns.max(1);
    let mut out = Vec::new();
    let mut row = 0;
    for (g, group) in groups.iter().enumerate() {
        for i in 0..group.items.len() {
            out.push(Spot {
                group: g,
                row: row + i / columns,
                column: i % columns,
            });
        }
        row += group.items.len().div_ceil(columns);
    }
    out
}

/// Where Up or Down from item `from` goes: the row above or below, the
/// nearest column it has. `None` past the first or last row.
pub fn vertical(spots: &[Spot], from: usize, down: bool) -> Option<usize> {
    let here = spots.get(from)?;
    let row = if down {
        here.row + 1
    } else {
        here.row.checked_sub(1)?
    };
    spots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.row == row)
        .min_by_key(|(_, s)| s.column.abs_diff(here.column))
        .map(|(i, _)| i)
}

/// The first item of the group before or after the one `from` is in, for
/// LT and RT. Stays in the first or last group.
pub fn jump_group(spots: &[Spot], from: usize, forward: bool) -> Option<usize> {
    let here = spots.get(from)?.group;
    let wanted = if forward {
        here + 1
    } else {
        // Back goes to the start of this group first, like a page up.
        let first = spots.iter().position(|s| s.group == here)?;
        if first < from {
            return Some(first);
        }
        here.checked_sub(1)?
    };
    spots.iter().position(|s| s.group == wanted)
}

/// The top of every row and of every group, measured from the top of the
/// list, and the list's whole height.
pub struct Rows {
    pub rows: Vec<f32>,
    pub groups: Vec<f32>,
    pub height: f32,
}

pub fn rows(groups: &[Group], columns: usize, row_h: f32, row_gap: f32, section_gap: f32) -> Rows {
    let columns = columns.max(1);
    let mut out = Rows {
        rows: Vec::new(),
        groups: Vec::new(),
        height: 0.0,
    };
    let mut y = 0.0;
    for group in groups {
        out.groups.push(y);
        let n = group.items.len().div_ceil(columns);
        for r in 0..n {
            out.rows.push(y);
            y += row_h + if r + 1 < n { row_gap } else { 0.0 };
        }
        out.height = y;
        y += section_gap;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn song(title: &str, artist: &str, duet: bool, video: bool) -> LibrarySong {
        LibrarySong {
            hash: String::new(),
            path: PathBuf::from(format!("/songs/{title}.txt")),
            title: title.to_owned(),
            artist: artist.to_owned(),
            year: None,
            genre: None,
            language: None,
            edition: None,
            tags: None,
            duet,
            audio: None,
            has_video: video,
            cover: None,
            preview_s: 0.0,
            reading: None,
            file_size: 0,
            file_mtime_ms: 0,
        }
    }

    fn sample() -> Vec<Entry> {
        entries(vec![
            song("Dancing Queen", "ABBA", false, true),
            song("The Winner Takes It All", "ABBA", false, false),
            song("Bohemian Rhapsody", "Queen", false, true),
            song(
                "Don’t Go Breaking My Heart",
                "Elton John & Kiki Dee",
                true,
                true,
            ),
            song("99 Luftballons", "Nena", false, false),
            song("Africa", "Toto", false, true),
        ])
    }

    fn titles(entries: &[Entry], group: &Group) -> Vec<String> {
        group
            .items
            .iter()
            .map(|&i| entries[i].song.title.clone())
            .collect()
    }

    #[test]
    fn browsing_groups_by_letter_in_order() {
        let e = sample();
        let g = groups(&e, Filter::All, "");
        let labels: Vec<String> = g.iter().map(|g| g.heading.label()).collect();
        assert_eq!(labels, ["#", "A", "B", "D", "W"]);
        assert_eq!(
            titles(&e, &g[3]),
            ["Dancing Queen", "Don’t Go Breaking My Heart"]
        );
    }

    #[test]
    fn filters_keep_only_their_songs() {
        let e = sample();
        let duets = groups(&e, Filter::Duets, "");
        assert_eq!(duets.len(), 1);
        assert_eq!(titles(&e, &duets[0]), ["Don’t Go Breaking My Heart"]);
        let video: usize = groups(&e, Filter::Video, "")
            .iter()
            .map(|g| g.items.len())
            .sum();
        assert_eq!(video, 4);
    }

    #[test]
    fn searching_shows_titles_then_artists() {
        let e = sample();
        let g = groups(&e, Filter::All, "queen");
        assert_eq!(g[0].heading, Heading::Match(MatchGroup::Title));
        assert_eq!(titles(&e, &g[0]), ["Dancing Queen"]);
        assert_eq!(g[1].heading, Heading::Match(MatchGroup::Artist));
        assert_eq!(titles(&e, &g[1]), ["Bohemian Rhapsody"]);
        assert!(groups(&e, Filter::All, "zzz").is_empty());
        assert!(finds_any(&e, Filter::All, "abb"));
        assert!(!finds_any(&e, Filter::All, "abbq"));
    }

    #[test]
    fn the_grid_fills_its_width() {
        // The design: 1120 wide fits seven covers of 146.
        let grid = Grid::fit(1120.0, 128.0, 16.0);
        assert_eq!(grid.columns, 7);
        assert!((grid.cover - 146.29).abs() < 0.01);
        assert_eq!(Grid::fit(50.0, 128.0, 16.0).columns, 1);
    }

    #[test]
    fn moves_go_through_rows_and_across_groups() {
        // Groups of 5 and 2 in 3 columns: rows 0, 1 and then 2.
        let groups = vec![
            Group {
                heading: Heading::Letter(Section::Letter('A')),
                items: vec![0, 1, 2, 3, 4],
            },
            Group {
                heading: Heading::Letter(Section::Letter('B')),
                items: vec![5, 6],
            },
        ];
        let s = spots(&groups, 3);
        assert_eq!(
            s[4],
            Spot {
                group: 0,
                row: 1,
                column: 1
            }
        );
        assert_eq!(
            s[5],
            Spot {
                group: 1,
                row: 2,
                column: 0
            }
        );
        // Down from column 2 of row 0: row 1 has no column 2, so column 1.
        assert_eq!(vertical(&s, 2, true), Some(4));
        assert_eq!(vertical(&s, 4, true), Some(6));
        assert_eq!(vertical(&s, 6, true), None);
        assert_eq!(vertical(&s, 1, false), None);
        assert_eq!(vertical(&s, 5, false), Some(3));
        assert_eq!(jump_group(&s, 1, true), Some(5));
        assert_eq!(jump_group(&s, 6, false), Some(5));
        assert_eq!(jump_group(&s, 5, false), Some(0));
        assert_eq!(jump_group(&s, 0, false), None);
        assert_eq!(jump_group(&s, 6, true), None);
        let r = rows(&groups, 3, 100.0, 20.0, 30.0);
        assert_eq!(r.rows, [0.0, 120.0, 250.0]);
        assert_eq!(r.groups, [0.0, 250.0]);
        assert_eq!(r.height, 350.0);
    }
}
