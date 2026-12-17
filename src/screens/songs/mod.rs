//! The song list. SPEC section 8, "Songs", designs `02` and `03`.
//!
//! A cover grid with a sticky letter per section, filters, search with an
//! on-screen keyboard, and the selected song in the footer. The D-pad moves
//! through the grid; A sings, Y picks a song at random, LB and RB change
//! the filter, LT and RT jump a letter. A real keyboard can type at any
//! time.
//!
//! The screen doesn't play anything itself: `preview` says which song's
//! preview should be playing, and the game plays it.
//!
//! Each cover shows the stars of the best result by anyone, and the footer
//! that result's points, singer and level. Menu (F10) opens the settings.

pub mod list;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::gpu::draw::{DrawList, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::input::glyphs::{Glyph, Symbols};
use crate::input::{Action, Press};
use crate::library::LibrarySong;
use crate::library::thumbs::Picture;
use crate::scoring::{Difficulty, POINTS_PER_STAR};
use crate::screens::covers::Covers;
use crate::search::Section;
use crate::store::records::SongBest;
use crate::strings;
use crate::theme::{Records, Rgba, Theme};
use crate::ui::hints::HintBar;
use crate::ui::key_caps::KeyCaps;
use crate::ui::motion::{self, Appear};
use crate::ui::neon;
use crate::ui::records::{self, Spin};
use crate::ui::text_cache::TextCache;
use crate::ui::widgets::{self, ButtonKind, KeyOn};
use crate::ui::{Rect, focus};
use list::{Entry, FILTERS, Filter, Grid, Group, Heading, Spot};

/// A song's preview starts after this long on it.
const PREVIEW_AFTER_S: f64 = 0.6;
/// The on-screen keyboard's letters, then Space and Delete.
const KEYS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ1234567890";
const SPACE_KEY: usize = 36;
const DELETE_KEY: usize = 37;
const KEY_COUNT: usize = 38;

/// What the screen wants after an update.
#[derive(Debug, Clone, PartialEq)]
pub enum SongsNext {
    Stay,
    Sing(Box<LibrarySong>),
    /// Menu (F10): the settings.
    Settings,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Grid,
    Search,
    KeysButton,
    Chip(usize),
    /// The settings button at the top right.
    SettingsButton,
    Key(usize),
}

/// What a pointer can be on: as drawn last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Focus(Focus),
    /// A song, by its index into `spots`.
    Song(usize),
    Sing,
    Surprise,
}

/// Fixed text, laid out once per theme.
struct Laid {
    title: TextBlock,
    placeholder: TextBlock,
    clear: TextBlock,
    chips: Vec<TextBlock>,
    keys: Vec<TextBlock>,
    surprise: TextBlock,
    sing: TextBlock,
    not_sung: TextBlock,
    duet: TextBlock,
    strip: Vec<(Section, TextBlock)>,
}

/// Text that changes: laid out again when it does.
#[derive(Default)]
struct Changing {
    query: Option<TextBlock>,
    count: Option<TextBlock>,
    headings: Vec<TextBlock>,
    message: Option<(TextBlock, Option<TextBlock>)>,
    footer: Option<(usize, TextBlock, TextBlock, TextBlock)>,
}

pub struct SongsScreen {
    theme: Theme,
    entries: Vec<Entry>,
    /// The best result on each song, by song hash.
    bests: HashMap<String, SongBest>,
    cache: TextCache,
    /// Still looking through the folders.
    loading: bool,
    folders: String,
    filter: Filter,
    query: String,
    keyboard: bool,
    groups: Vec<Group>,
    spots: Vec<Spot>,
    columns: usize,
    /// Index into `spots` (list order).
    selected: usize,
    focus: Focus,
    scroll: f32,
    /// Seconds on the selected song, for the preview.
    since: f64,
    /// Keys of the on-screen keyboard that would still find a song.
    keys_ok: [bool; KEY_COUNT],
    hints: HintBar,
    /// The buttons shown on the search field, the keyboard and the footer.
    caps: KeyCaps,
    laid: Option<Laid>,
    changing: Changing,
    /// Each entry's title and artist, cut to this cover width.
    items: HashMap<usize, (TextBlock, TextBlock)>,
    item_width: f32,
    /// The last frame's size in design units.
    size: (f32, f32),
    seed: u64,
    /// The preview's beat, 1 on it falling to 0.
    beat: f32,
    /// The keyboard sliding in, and the selected song's details.
    keyboard_appear: Appear,
    footer_appear: Appear,
    /// Records (themes with `[records]`): the selected one's turn, and how
    /// far each record has slid out, by song (0 to 1, gone when back in).
    spin: Spin,
    slides: HashMap<PathBuf, f32>,
    /// The selected record should turn: its preview plays, or previews
    /// are off.
    turning: bool,
    /// Where everything that can be pointed at was drawn last.
    hits: Vec<(Hit, Rect)>,
}

impl SongsScreen {
    /// `folders` names the song folders, for "no songs found".
    pub fn new(theme: Theme, folders: String) -> SongsScreen {
        let mut screen = SongsScreen {
            theme,
            entries: Vec::new(),
            bests: HashMap::new(),
            cache: TextCache::default(),
            loading: true,
            folders,
            filter: Filter::All,
            query: String::new(),
            keyboard: false,
            groups: Vec::new(),
            spots: Vec::new(),
            columns: 1,
            selected: 0,
            focus: Focus::Grid,
            hits: Vec::new(),
            scroll: 0.0,
            since: 0.0,
            keys_ok: [true; KEY_COUNT],
            hints: HintBar::new(&[]),
            caps: KeyCaps::new(&[
                Glyph::Action(Action::Confirm),
                Glyph::Action(Action::Back),
                Glyph::Action(Action::Search),
                Glyph::Action(Action::Random),
            ]),
            laid: None,
            changing: Changing::default(),
            items: HashMap::new(),
            item_width: 0.0,
            size: (1280.0, 720.0),
            seed: 0x9e37_79b9_7f4a_7c15,
            beat: 0.0,
            keyboard_appear: Appear::default(),
            footer_appear: Appear::default(),
            spin: Spin::default(),
            slides: HashMap::new(),
            turning: false,
        };
        screen.set_hints();
        screen
    }

    /// The theme changed in the settings: everything is laid out again.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.laid = None;
        self.items.clear();
        self.changing = Changing::default();
        self.cache = TextCache::default();
    }

    /// The song folders changed, for "no songs found".
    pub fn set_folders(&mut self, folders: String) {
        self.folders = folders;
        self.changing = Changing::default();
        self.laid = None;
    }

    /// The library is looking through the folders again.
    pub fn set_loading(&mut self) {
        self.loading = true;
        self.changing = Changing::default();
    }

    /// How many songs were found below each folder.
    pub fn folder_counts(&self, folders: &[std::path::PathBuf]) -> Vec<usize> {
        folders
            .iter()
            .map(|f| {
                self.entries
                    .iter()
                    .filter(|e| e.song.path.starts_with(f))
                    .count()
            })
            .collect()
    }

    /// The selected song's cover, for the settings' live preview.
    pub fn selected_cover(&self) -> Option<std::path::PathBuf> {
        self.selected_song().and_then(|s| s.cover.clone())
    }

    /// New songs from the library. The selected song stays selected if it
    /// is still there. `done`: the folders have been looked through.
    pub fn set_songs(&mut self, songs: Vec<LibrarySong>, done: bool) {
        let keep = self.selected_song().map(|s| s.path.clone());
        self.entries = list::entries(songs);
        for entry in &mut self.entries {
            entry.best = self.bests.get(&entry.song.hash).cloned();
        }
        self.loading = !done;
        self.items.clear();
        self.rebuild(keep);
    }

    /// The best result on each song, after a song was sung or at start.
    pub fn set_bests(&mut self, bests: HashMap<String, SongBest>) {
        let keep = self.selected_song().map(|s| s.path.clone());
        for entry in &mut self.entries {
            entry.best = bests.get(&entry.song.hash).cloned();
        }
        self.bests = bests;
        let since = self.since;
        self.rebuild(keep);
        self.since = since;
    }

    pub fn song_count(&self) -> usize {
        self.entries.len()
    }

    fn selected_entry(&self) -> Option<usize> {
        let spot = self.spots.get(self.selected)?;
        let group = self.groups.get(spot.group)?;
        let first = self.spots.iter().position(|s| s.group == spot.group)?;
        group.items.get(self.selected - first).copied()
    }

    fn selected_song(&self) -> Option<&LibrarySong> {
        self.selected_entry().map(|i| &self.entries[i].song)
    }

    /// The entry at list position `at`.
    fn entry_at(&self, at: usize) -> Option<usize> {
        let spot = self.spots.get(at)?;
        let first = self.spots.iter().position(|s| s.group == spot.group)?;
        self.groups.get(spot.group)?.items.get(at - first).copied()
    }

    /// The groups again after a change of songs, filter or query. Selects
    /// the song at `keep` if it is shown, else the first one.
    fn rebuild(&mut self, keep: Option<PathBuf>) {
        self.groups = list::groups(&self.entries, self.filter, &self.query);
        self.spots = list::spots(&self.groups, self.columns);
        self.selected = keep
            .and_then(|path| {
                (0..self.spots.len()).find(|&at| {
                    self.entry_at(at)
                        .is_some_and(|e| self.entries[e].song.path == path)
                })
            })
            .unwrap_or(0);
        for (i, ok) in self.keys_ok.iter_mut().enumerate() {
            *ok = match i {
                SPACE_KEY => !self.query.is_empty() && !self.query.ends_with(' '),
                DELETE_KEY => !self.query.is_empty(),
                _ => {
                    let c = KEYS.chars().nth(i).unwrap_or(' ').to_ascii_lowercase();
                    list::finds_any(&self.entries, self.filter, &format!("{}{c}", self.query))
                }
            };
        }
        if let Focus::Key(k) = self.focus
            && !self.keys_ok[k]
        {
            self.focus = self.first_key().map_or(Focus::Search, Focus::Key);
        }
        self.since = 0.0;
        self.changing = Changing::default();
    }

    fn first_key(&self) -> Option<usize> {
        self.keys_ok.iter().position(|ok| *ok)
    }

    /// Which song's preview should be playing, and from where: the selected
    /// song once it has been selected for a moment.
    pub fn preview(&self) -> Option<(PathBuf, f64)> {
        if self.since < PREVIEW_AFTER_S {
            return None;
        }
        let song = self.selected_song()?;
        Some((song.audio.clone()?, song.preview_s))
    }

    /// How hard the preview's beat hits now, 1 to 0: Sing swells with it.
    pub fn set_beat(&mut self, beat: f32) {
        self.beat = beat;
    }

    /// A different random start each run (any value but 0).
    pub fn set_seed(&mut self, seed: u64) {
        self.seed = seed.max(1);
    }

    /// A song with sound at random, other than `not`: for the start screen.
    pub fn random_song(&mut self, not: Option<&Path>) -> Option<LibrarySong> {
        let random = self.next_random();
        let pool: Vec<&LibrarySong> = self
            .entries
            .iter()
            .map(|e| &e.song)
            .filter(|s| s.audio.is_some() && Some(s.path.as_path()) != not)
            .collect();
        if pool.is_empty() {
            return None;
        }
        Some(pool[(random % pool.len() as u64) as usize].clone())
    }

    /// Selects the song at `path`, already playing: its preview goes on
    /// without the wait.
    pub fn select_playing(&mut self, path: PathBuf) {
        self.rebuild(Some(path));
        self.since = PREVIEW_AFTER_S;
    }

    /// The selected song's preview at once, without the wait: for the
    /// settings, which keep the music going.
    pub fn selected_preview(&self) -> Option<(PathBuf, f64)> {
        let song = self.selected_song()?;
        Some((song.audio.clone()?, song.preview_s))
    }

    pub fn is_animating(&self) -> bool {
        let target = self.scroll_target();
        (self.scroll - target).abs() > 0.5
            || (self.since < PREVIEW_AFTER_S && !self.spots.is_empty())
            || self.records_moving()
    }

    /// A record turns or slides.
    fn records_moving(&self) -> bool {
        if self.theme.records.is_none() {
            return false;
        }
        let selected = self.selected_song().map(|s| s.path.as_path());
        let sliding = self.slides.iter().any(|(path, amount)| {
            let out = Some(path.as_path()) == selected;
            (out && *amount < 1.0) || (!out && *amount > 0.0)
        });
        let unslid = selected.is_some_and(|p| !self.slides.contains_key(p));
        self.spin.is_turning() || self.turning || sliding || unslid
    }

    /// Whether the selected song's record should turn: its preview plays
    /// (or previews are off) and the sparkles aren't off.
    pub fn set_turning(&mut self, turning: bool) {
        self.turning = turning;
    }

    /// Records slide out and back and turn, `dt` seconds on.
    fn move_records(&mut self, dt: f32) {
        let Some(look) = &self.theme.records else {
            return;
        };
        let selected = self.selected_song().map(|s| s.path.clone());
        if let Some(path) = &selected {
            self.slides.entry(path.clone()).or_insert(0.0);
        }
        for (path, amount) in &mut self.slides {
            let out = Some(path) == selected.as_ref();
            *amount = records::slide(*amount, out, dt, look.songs_slide_s);
        }
        self.slides
            .retain(|path, amount| *amount > 0.0 || Some(path) == selected.as_ref());
        self.spin.update(dt, self.turning, look);
    }

    fn set_hints(&mut self) {
        let typing = matches!(self.focus, Focus::Key(_));
        if typing {
            self.hints.set(&[
                (Glyph::Action(Action::Confirm), strings::HINT_TYPE),
                (Glyph::Action(Action::Back), strings::HINT_DELETE),
                (Glyph::Action(Action::Search), strings::HINT_SPACE),
                (Glyph::Action(Action::Random), strings::HINT_CLOSE_KEYBOARD),
                (Glyph::Tabs, strings::HINT_FILTERS),
            ]);
        } else {
            self.hints.set(&[
                (Glyph::Action(Action::Confirm), strings::HINT_SING),
                (Glyph::Action(Action::Back), strings::HINT_BACK),
                (Glyph::Action(Action::Search), strings::HINT_SEARCH),
                (Glyph::Action(Action::Random), strings::HINT_SURPRISE),
                (Glyph::Tabs, strings::HINT_FILTERS),
                (Glyph::Letters, strings::HINT_LETTER),
                (Glyph::Action(Action::Pause), strings::HINT_SETTINGS),
            ]);
        }
    }

    /// `typed`: text from a real keyboard since the last update.
    pub fn update(&mut self, presses: &[Press], typed: &str, dt: f64) -> SongsNext {
        self.since += dt;
        for c in typed.chars() {
            // "/" opens the search (Action::Search); it isn't typed.
            if !c.is_control() && c != '/' {
                self.type_text(&c.to_string());
            }
        }
        for press in presses {
            if press.action == Action::Pause {
                return SongsNext::Settings;
            }
            let next = self.handle(*press);
            if next != SongsNext::Stay {
                return next;
            }
        }
        self.set_hints();
        let target = self.scroll_target();
        let speed = f64::from(self.theme.songs.scroll_speed);
        let follow = 1.0 - (-speed * dt).exp();
        self.scroll += (target - self.scroll) * follow as f32;
        if (target - self.scroll).abs() < 0.5 {
            self.scroll = target;
        }
        self.move_records(dt as f32);
        SongsNext::Stay
    }

    fn type_text(&mut self, text: &str) {
        if text == " " && (self.query.is_empty() || self.query.ends_with(' ')) {
            return;
        }
        self.query.push_str(text);
        self.rebuild(None);
    }

    fn erase(&mut self) {
        if self.query.pop().is_some() {
            let keep = self.selected_song().map(|s| s.path.clone());
            self.rebuild(keep);
        }
    }

    fn set_filter(&mut self, filter: Filter) {
        if self.filter != filter {
            self.filter = filter;
            let keep = self.selected_song().map(|s| s.path.clone());
            self.rebuild(keep);
        }
    }

    fn step_filter(&mut self, by: isize) {
        let at = FILTERS.iter().position(|f| *f == self.filter).unwrap_or(0) as isize;
        let next = (at + by).rem_euclid(FILTERS.len() as isize) as usize;
        self.set_filter(FILTERS[next]);
    }

    fn select(&mut self, at: usize) {
        if at != self.selected && at < self.spots.len() {
            self.selected = at;
            self.since = 0.0;
            self.footer_appear.restart();
            self.changing.footer = None;
        }
    }

    fn open_keyboard(&mut self) {
        if !self.keyboard {
            self.keyboard_appear.restart();
        }
        self.keyboard = true;
        self.focus = self.first_key().map_or(Focus::Search, Focus::Key);
    }

    /// xorshift: any song will do, it needn't be good randomness.
    fn next_random(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }

    fn surprise(&mut self) {
        self.next_random();
        let pool: Vec<usize> = list::groups(&self.entries, self.filter, "")
            .into_iter()
            .flat_map(|g| g.items)
            .collect();
        if pool.is_empty() {
            return;
        }
        let pick = pool[(self.seed % pool.len() as u64) as usize];
        self.query.clear();
        let path = self.entries[pick].song.path.clone();
        self.rebuild(Some(path));
        self.focus = Focus::Grid;
    }

    fn handle(&mut self, press: Press) -> SongsNext {
        let action = press.action;
        // These work wherever focus is.
        match action {
            Action::PreviousTab => {
                self.step_filter(-1);
                return SongsNext::Stay;
            }
            Action::NextTab => {
                self.step_filter(1);
                return SongsNext::Stay;
            }
            Action::Erase => {
                self.erase();
                return SongsNext::Stay;
            }
            _ => {}
        }
        match self.focus {
            Focus::Key(k) => self.on_keyboard(k, press),
            Focus::Grid => self.on_grid(press),
            header => self.on_header(header, action),
        }
    }

    fn on_grid(&mut self, press: Press) -> SongsNext {
        match press.action {
            Action::Confirm => {
                if let Some(song) = self.selected_song() {
                    return SongsNext::Sing(Box::new(song.clone()));
                }
            }
            Action::Back => {
                if !self.query.is_empty() {
                    self.query.clear();
                    let keep = self.selected_song().map(|s| s.path.clone());
                    self.rebuild(keep);
                } else if self.keyboard {
                    self.keyboard = false;
                } else {
                    return SongsNext::Quit;
                }
            }
            Action::Search => self.open_keyboard(),
            Action::Random => self.surprise(),
            Action::PreviousLetter | Action::NextLetter => {
                let forward = press.action == Action::NextLetter;
                if let Some(at) = list::jump_group(&self.spots, self.selected, forward) {
                    self.select(at);
                }
            }
            Action::Up => match list::vertical(&self.spots, self.selected, false) {
                Some(at) => self.select(at),
                None if !press.repeat => self.focus = Focus::Search,
                None => {}
            },
            Action::Down => {
                if let Some(at) = list::vertical(&self.spots, self.selected, true) {
                    self.select(at);
                }
            }
            Action::Left => {
                let column = self.spots.get(self.selected).map_or(0, |s| s.column);
                if column == 0 && self.keyboard && !press.repeat {
                    self.focus_keyboard_from_grid();
                } else if self.selected > 0 {
                    self.select(self.selected - 1);
                }
            }
            // `select` ignores a move past the last song.
            Action::Right => self.select(self.selected + 1),
            _ => {}
        }
        SongsNext::Stay
    }

    fn focus_keyboard_from_grid(&mut self) {
        let rects = self.key_rects();
        let row_y = self.selected_rect().map_or(0.0, |r| r.centre().1);
        // The usable key nearest the selected cover's height, from the
        // right-hand side.
        let best = (0..KEY_COUNT)
            .filter(|&k| self.keys_ok[k])
            .min_by(|&a, &b| {
                let cost = |k: usize| {
                    let (x, y) = rects[k].centre();
                    (y - row_y).abs() * 2.5 - x
                };
                cost(a).total_cmp(&cost(b))
            });
        if let Some(k) = best {
            self.focus = Focus::Key(k);
        }
    }

    fn on_keyboard(&mut self, key: usize, press: Press) -> SongsNext {
        match press.action {
            Action::Confirm => match key {
                SPACE_KEY => self.type_text(" "),
                DELETE_KEY => self.erase(),
                k => {
                    let c = KEYS.chars().nth(k).unwrap_or(' ').to_ascii_lowercase();
                    self.type_text(&c.to_string());
                }
            },
            Action::Back => {
                if self.query.is_empty() {
                    self.keyboard = false;
                    self.focus = Focus::Grid;
                } else {
                    self.erase();
                }
            }
            Action::Search => self.type_text(" "),
            Action::Random => {
                self.keyboard = false;
                self.focus = Focus::Grid;
            }
            action => {
                let Some(direction) = action.direction() else {
                    return SongsNext::Stay;
                };
                let rects = self.key_rects();
                let usable: Vec<usize> = (0..KEY_COUNT)
                    .filter(|&k| self.keys_ok[k] || k == key)
                    .collect();
                let here = usable.iter().position(|&k| k == key).unwrap_or(0);
                let shown: Vec<Rect> = usable.iter().map(|&k| rects[k]).collect();
                match focus::nearest(&shown, here, direction) {
                    Some(to) => self.focus = Focus::Key(usable[to]),
                    None if press.repeat => {}
                    None => match direction {
                        crate::input::repeat::Direction::Right if !self.spots.is_empty() => {
                            self.focus = Focus::Grid;
                        }
                        crate::input::repeat::Direction::Up => self.focus = Focus::Search,
                        _ => {}
                    },
                }
            }
        }
        SongsNext::Stay
    }

    fn on_header(&mut self, at: Focus, action: Action) -> SongsNext {
        let order: Vec<Focus> = [Focus::Search, Focus::KeysButton]
            .into_iter()
            .chain((0..FILTERS.len()).map(Focus::Chip))
            .chain([Focus::SettingsButton])
            .collect();
        let i = order.iter().position(|f| *f == at).unwrap_or(0);
        match action {
            Action::Left if i > 0 => self.focus = order[i - 1],
            Action::Right if i + 1 < order.len() => self.focus = order[i + 1],
            Action::Down => {
                self.focus = if self.keyboard && matches!(at, Focus::Search | Focus::KeysButton) {
                    self.first_key().map_or(Focus::Grid, Focus::Key)
                } else {
                    Focus::Grid
                };
            }
            Action::Confirm => match at {
                Focus::Search => self.open_keyboard(),
                Focus::KeysButton => {
                    if self.keyboard {
                        self.keyboard = false;
                    } else {
                        self.open_keyboard();
                    }
                }
                Focus::Chip(c) => self.set_filter(FILTERS[c]),
                Focus::SettingsButton => return SongsNext::Settings,
                _ => {}
            },
            Action::Back => self.focus = Focus::Grid,
            Action::Search => self.open_keyboard(),
            Action::Random => self.surprise(),
            _ => {}
        }
        SongsNext::Stay
    }
}

// Layout. Everything is measured from the last frame's size, so moves and
// drawing agree.
impl SongsScreen {
    fn view_top(&self) -> f32 {
        self.theme.songs.grid_top
    }

    fn view_bottom(&self) -> f32 {
        let s = &self.theme.songs;
        self.size.1 - s.footer_height - s.hints_height
    }

    fn grid_left(&self) -> f32 {
        let s = &self.theme.songs;
        let keyboard = if self.keyboard { s.keyboard_width } else { 0.0 };
        keyboard + s.padding + s.letter_width + s.letter_gap
    }

    fn grid(&self) -> Grid {
        let s = &self.theme.songs;
        // Room for the last column's record to slide out.
        let record = self.theme.records.as_ref().map_or(0.0, |r| r.songs_out);
        let right = self.size.0 - s.strip_width - s.grid_right - record;
        Grid::fit(right - self.grid_left(), s.min_cover, s.column_gap)
    }

    fn row_height(&self, grid: &Grid) -> f32 {
        let s = &self.theme.songs;
        grid.cover + s.item_top + s.item_title_height + s.item_artist_height + s.item_stars_height
    }

    fn rows(&self, grid: &Grid) -> list::Rows {
        let s = &self.theme.songs;
        list::rows(
            &self.groups,
            grid.columns,
            self.row_height(grid),
            s.row_gap,
            s.section_gap,
        )
    }

    /// Where the list should be scrolled to show the selected song.
    fn scroll_target(&self) -> f32 {
        let grid = self.grid();
        let rows = self.rows(&grid);
        let view = self.view_bottom() - self.view_top();
        let margin = self.theme.songs.row_gap;
        let max = (rows.height + self.theme.songs.section_gap - view).max(0.0);
        let Some(spot) = self.spots.get(self.selected) else {
            return 0.0;
        };
        let top = rows.rows.get(spot.row).copied().unwrap_or(0.0);
        let bottom = top + self.row_height(&grid);
        let mut target = self.scroll;
        if top - target < margin {
            target = top - margin;
        }
        if bottom - target > view - margin {
            target = bottom - view + margin;
        }
        // The first row sits at the top, not a margin below it.
        if spot.row == 0 {
            target = 0.0;
        }
        target.clamp(0.0, max)
    }

    fn selected_rect(&self) -> Option<Rect> {
        let grid = self.grid();
        let rows = self.rows(&grid);
        let spot = self.spots.get(self.selected)?;
        let y = rows.rows.get(spot.row)? + self.view_top() - self.scroll;
        Some(Rect::new(
            self.grid_left() + grid.x(spot.column),
            y,
            grid.cover,
            grid.cover,
        ))
    }

    fn key_rects(&self) -> Vec<Rect> {
        let s = &self.theme.songs;
        let columns = s.keyboard_columns.max(1) as usize;
        let left = s.padding;
        let width = s.keyboard_width - s.padding - s.padding / 7.0;
        let key_w = (width - s.key_gap * (columns as f32 - 1.0)) / columns as f32;
        let top = self.view_top();
        let mut out = Vec::with_capacity(KEY_COUNT);
        for k in 0..KEYS.len() {
            let (row, col) = (k / columns, k % columns);
            out.push(Rect::new(
                left + col as f32 * (key_w + s.key_gap),
                top + row as f32 * (s.key_height + s.key_gap),
                key_w,
                s.key_height,
            ));
        }
        let row = KEYS.len().div_ceil(columns) as f32;
        let y = top + row * (s.key_height + s.key_gap);
        let half = (width - s.key_gap) / 2.0;
        out.push(Rect::new(left, y, half, s.key_height));
        out.push(Rect::new(left + half + s.key_gap, y, half, s.key_height));
        out
    }
}

// Drawing.
impl SongsScreen {
    fn lay_out(&mut self, text: &mut Text) {
        if self.laid.is_some() {
            return;
        }
        text.set_family(&self.theme.font);
        let s = &self.theme.songs;
        let style = TextStyle::new;
        let chip = style(s.chip_size, s.chip_weight);
        let key = style(s.key_size, s.key_weight);
        let wide = style(s.key_wide_size, s.key_weight);
        let mut keys: Vec<TextBlock> = KEYS
            .chars()
            .map(|c| text.layout(&c.to_string(), key))
            .collect();
        keys.push(text.layout(strings::tr(strings::SPACE), wide));
        keys.push(text.layout(strings::tr(strings::DELETE), wide));
        let strip = style(s.strip_size, s.strip_weight).with_line_height(s.strip_size);
        self.laid = Some(Laid {
            title: text.layout(
                strings::tr(strings::SONGS),
                style(s.title_size, s.title_weight),
            ),
            placeholder: text.layout(
                strings::tr(strings::SEARCH_PLACEHOLDER),
                style(s.search_size, s.item_weight),
            ),
            clear: text.layout(
                strings::tr(strings::CLEAR),
                style(s.small_size, s.item_weight),
            ),
            chips: FILTERS
                .iter()
                .map(|f| text.layout(f.label(), chip))
                .collect(),
            keys,
            surprise: text.layout(
                strings::tr(strings::SURPRISE_ME),
                style(s.surprise_size, s.surprise_weight),
            ),
            sing: text.layout(
                strings::tr(strings::SING),
                style(s.sing_size, s.sing_weight),
            ),
            not_sung: text.layout(
                strings::tr(strings::NOT_SUNG_YET),
                style(s.footer_score_size, s.item_weight),
            ),
            duet: text.layout(
                strings::tr(strings::DUET),
                style(s.duet_size, s.duet_weight),
            ),
            strip: Section::all()
                .into_iter()
                .map(|sec| (sec, text.layout(&sec.label(), strip)))
                .collect(),
        });
    }

    fn lay_out_changing(&mut self, text: &mut Text) {
        let s = &self.theme.songs;
        let style = TextStyle::new;
        if self.changing.query.is_none() && !self.query.is_empty() {
            self.changing.query =
                Some(text.layout(&self.query, style(s.search_size, s.item_weight)));
        }
        if self.changing.count.is_none() {
            let shown: usize = self.groups.iter().map(|g| g.items.len()).sum();
            self.changing.count = Some(text.layout(
                &strings::song_count(shown),
                style(s.count_size, s.item_weight),
            ));
        }
        if self.changing.headings.len() != self.groups.len() {
            self.changing.headings = self
                .groups
                .iter()
                .map(|g| {
                    let size = match g.heading {
                        Heading::Letter(_) => s.letter_size,
                        Heading::Match(_) => s.group_size,
                    };
                    let st = style(size, s.letter_weight).with_line_height((size * 1.1).ceil());
                    text.layout(&g.heading.label(), st)
                })
                .collect();
        }
        if self.changing.message.is_none() && self.spots.is_empty() {
            let big = style(s.empty_size, s.item_weight);
            let small = style(s.footer_meta_size, s.item_weight);
            self.changing.message = Some(if self.loading {
                (
                    text.layout(strings::tr(strings::LOOKING_FOR_SONGS), big),
                    None,
                )
            } else if self.entries.is_empty() {
                (
                    text.layout(&strings::no_songs(&self.folders), big),
                    Some(text.layout(strings::tr(strings::NO_SONGS_HELP), small)),
                )
            } else {
                (text.layout(strings::tr(strings::NO_MATCH), big), None)
            });
        }
        let selected = self.selected_entry();
        let stale = self.changing.footer.as_ref().map(|f| f.0) != selected;
        if stale && let Some(e) = selected {
            let song = &self.entries[e].song;
            let mut meta: Vec<String> = Vec::new();
            meta.extend(song.year.map(|y| y.to_string()));
            meta.extend(song.genre.clone());
            meta.extend(song.language.clone());
            if song.duet {
                meta.push(strings::tr(strings::DUET).to_owned());
            }
            if song.has_video {
                meta.push(strings::tr(strings::VIDEO).to_owned());
            }
            let max = self.size.0 / 2.0;
            self.changing.footer = Some((
                e,
                widgets::fitted(
                    text,
                    &song.title,
                    style(s.footer_title_size, s.footer_title_weight),
                    max,
                ),
                widgets::fitted(
                    text,
                    &song.artist,
                    style(s.footer_artist_size, s.item_weight),
                    max,
                ),
                widgets::fitted(
                    text,
                    &meta.join(", "),
                    style(s.footer_meta_size, s.item_weight),
                    max,
                ),
            ));
        }
    }

    /// `covers`: the pictures on the GPU, shared by all screens.
    pub fn draw(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        symbols: Symbols,
        covers: &mut Covers,
    ) {
        self.size = (list.width, list.height);
        let grid = self.grid();
        if grid.columns != self.columns {
            self.columns = grid.columns;
            let keep = self.selected_song().map(|s| s.path.clone());
            let since = self.since;
            self.rebuild(keep);
            self.since = since;
        }
        if (grid.cover - self.item_width).abs() > 0.5 {
            self.items.clear();
            self.item_width = grid.cover;
        }
        self.lay_out(text);
        self.lay_out_changing(text);
        self.caps.prepare(text, &self.theme, symbols);

        self.hits.clear();
        self.draw_backdrop(list, covers);
        self.draw_grid(list, text, &grid, covers);
        self.draw_strip(list, text);
        let mut hits = Vec::new();
        if self.keyboard {
            self.draw_keyboard(list, text, &mut hits);
        }
        self.draw_header(list, text, &mut hits);
        self.hits.append(&mut hits);
        self.draw_footer(list, text, symbols, covers);
    }

    /// The song grid, for scrolling by pointing at its edges.
    pub fn scroll_area(&self) -> Option<Rect> {
        let s = &self.theme.songs;
        let (top, bottom) = (self.view_top(), self.view_bottom());
        let left = self.grid_left();
        (!self.spots.is_empty())
            .then(|| Rect::new(left, top, self.size.0 - s.padding - left, bottom - top))
    }

    /// A row up or down the grid, from pointing at its edge; never out of
    /// it.
    pub fn scroll_step(&mut self, down: bool) {
        self.focus = Focus::Grid;
        if let Some(at) = list::vertical(&self.spots, self.selected, down) {
            self.select(at);
        }
    }

    /// A pointer at `at` (SPEC section 11, Pointing): what is under it
    /// takes focus, a song is selected. Returns what a click there
    /// presses: a click on the selected song sings it.
    pub fn point(&mut self, at: (f32, f32)) -> Vec<Action> {
        let Some(hit) = crate::ui::hit(&self.hits, at) else {
            return Vec::new();
        };
        match hit {
            Hit::Focus(focus) => {
                self.focus = focus;
                vec![Action::Confirm]
            }
            Hit::Song(i) => {
                let was = self.focus == Focus::Grid && self.selected == i;
                self.focus = Focus::Grid;
                self.select(i);
                if was {
                    vec![Action::Confirm]
                } else {
                    Vec::new()
                }
            }
            Hit::Sing => {
                self.focus = Focus::Grid;
                vec![Action::Confirm]
            }
            Hit::Surprise => vec![Action::Random],
        }
    }

    fn draw_backdrop(&mut self, list: &mut DrawList, covers: &mut Covers) {
        let theme = &self.theme;
        let s = &theme.songs;
        neon::ground(list, theme);
        if s.backdrop_opacity > 0.0
            && let Some(cover) = self.selected_song().and_then(|song| song.cover.clone())
        {
            let mut uploads = Vec::new();
            if let Some(slot) = covers.slot(&Picture::Cover(cover), &mut uploads) {
                // Larger than the window, so its edges stay out of sight.
                let side = list.width.max(list.height) * 1.2;
                let x = (list.width - side) / 2.0;
                let y = (list.height - side) / 2.0;
                list.cover((x, y, side, side), slot, 0.0, s.backdrop_opacity);
            }
            list.cover_uploads.extend(uploads);
        }
        list.rect(
            0.0,
            0.0,
            list.width,
            list.height,
            &Shape::filled(s.backdrop_dim),
        );
    }

    fn draw_grid(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        grid: &Grid,
        covers: &mut Covers,
    ) {
        let top = self.view_top();
        let bottom = self.view_bottom();
        let rows = self.rows(grid);
        let left = self.grid_left();
        let row_h = self.row_height(grid);
        let selected_rect = self.selected_rect();
        let beat = self.beat;
        let (scroll, selected_at, grid_focused) =
            (self.scroll, self.selected, self.focus == Focus::Grid);
        let Self {
            theme,
            items,
            entries,
            groups,
            spots,
            changing,
            laid,
            slides,
            spin,
            hits,
            ..
        } = self;
        let angle = spin.angle;
        let theme = &*theme;
        let s = &theme.songs;
        let ui = &theme.ui;
        let letter_x = left - s.letter_width - s.letter_gap;
        // From under the header, so the ring around the first row shows.
        let clip_top = s.header_top + s.header_height;
        list.set_clip(Some((0.0, clip_top, list.width, bottom - clip_top)));

        if let Some((message, help)) = &changing.message {
            let y = top + (bottom - top) / 3.0;
            let x = left + (list.width - left - message.width) / 2.0 - s.letter_width;
            text.draw(list, message, x, y, |_| ui.text);
            if let Some(help) = help {
                let x = left + (list.width - left - help.width) / 2.0 - s.letter_width;
                text.draw(list, help, x, y + message.height + s.item_top, |_| {
                    ui.text_soft
                });
            }
        }

        let mut uploads = Vec::new();
        // Records sliding out, with their covers, for after the rest.
        let mut out: Vec<(Face, f32, bool)> = Vec::new();
        for (at, spot) in spots.iter().enumerate() {
            let Some(&row_top) = rows.rows.get(spot.row) else {
                continue;
            };
            let y = row_top + top - scroll;
            if y + row_h < top || y > bottom {
                continue;
            }
            let Some(e) = entry_index(groups, spots, at) else {
                continue;
            };
            let x = left + grid.x(spot.column);
            // What shows of it, under the header and above the footer.
            let (shown_top, shown_bottom) = (y.max(clip_top), (y + row_h).min(bottom));
            if shown_bottom > shown_top {
                let rect = Rect::new(x, shown_top, grid.cover, shown_bottom - shown_top);
                hits.push((Hit::Song(at), rect));
            }
            let song = &entries[e].song;
            let selected = at == selected_at;
            let slot = song
                .cover
                .as_ref()
                .and_then(|c| covers.slot(&Picture::Cover(c.clone()), &mut uploads));
            let slid = slides.get(&song.path).copied().unwrap_or(0.0);
            let face = Face {
                song,
                slot,
                at: (x, y),
                size: grid.cover,
                duet: laid.as_ref().map(|l| &l.duet),
            };
            if slid > 0.0 {
                // Drawn after the others: over its neighbour, under its own
                // cover.
                out.push((face, motion::ease_out(slid), at == selected_at));
            } else {
                if let Some(look) = &theme.records {
                    let record = record_behind(look, &face, 0.0);
                    records::draw(list, look, record, records::cover(look, slot), 0.0, 1.0);
                }
                draw_face(list, text, theme, &face, 0.0);
            }
            let (title, artist) = items.entry(e).or_insert_with(|| {
                let style = TextStyle::new(s.item_title_size, s.item_title_weight)
                    .with_line_height(s.item_title_height);
                let small = TextStyle::new(s.item_artist_size, s.item_weight)
                    .with_line_height(s.item_artist_height);
                (
                    widgets::fitted(text, &song.title, style, grid.cover),
                    widgets::fitted(text, &song.artist, small, grid.cover),
                )
            });
            let ink = if selected { s.item_selected } else { ui.text };
            let ty = y + grid.cover + s.item_top;
            text.draw(list, title, x, ty, |_| ink);
            text.draw(list, artist, x, ty + s.item_title_height, |_| ui.text_soft);
            if let Some(best) = &entries[e].best {
                let star_y =
                    ty + s.item_title_height + s.item_artist_height + s.item_stars_height / 2.0;
                draw_stars(
                    list,
                    theme,
                    best,
                    (x, star_y),
                    s.item_star_size,
                    s.item_star_gap,
                );
            }
        }
        if let Some(look) = &theme.records {
            for (face, slid, selected) in &out {
                let record = record_behind(look, face, *slid);
                let turn = if *selected { angle } else { 0.0 };
                let label = records::cover(look, face.slot);
                records::draw(list, look, record, label, turn, 1.0);
                draw_face(list, text, theme, face, *slid * look.songs_shift);
            }
        }
        list.cover_uploads.extend(uploads);

        // The selected cover moves left as its record slides out.
        let shift = theme.records.as_ref().map_or(0.0, |look| {
            let path = spots
                .get(selected_at)
                .and_then(|_| entry_index(groups, spots, selected_at))
                .map(|e| &entries[e].song.path);
            let slid = path.and_then(|p| slides.get(p)).copied().unwrap_or(0.0);
            motion::ease_out(slid) * look.songs_shift
        });
        let selected_rect = selected_rect.map(|r| Rect::new(r.x - shift, r.y, r.w, r.h));

        // The ring around the selected cover, when the grid has focus.
        // It glides from cover to cover, and swells and glows on the
        // preview's beat.
        if grid_focused && let Some(rect) = selected_rect {
            let out = s.ring_gap + s.ring_width + s.ring_beat_grow * beat;
            let ring = motion::glide(rect, theme.widgets.motion_glide).grown(out);
            let shape = Shape::rounded(Rgba::TRANSPARENT, s.cover_radius + out)
                .with_outline(s.ring_width, s.ring)
                .with_glow(s.ring_glow + s.ring_beat_glow * beat, s.ring_glow_color);
            list.rect(ring.x, ring.y, ring.w, ring.h, &shape);
        }

        // Sticky headings: each stays at the top while its group scrolls
        // under it, and is pushed up by the next.
        for (g, heading) in changing.headings.iter().enumerate() {
            let Some(&group_top) = rows.groups.get(g) else {
                continue;
            };
            let end = rows
                .groups
                .get(g + 1)
                .copied()
                .unwrap_or(rows.height + s.section_gap)
                - s.section_gap;
            let start = group_top + top - scroll;
            let y = start.max(top).min(end + top - scroll - heading.height);
            if y + heading.height < top || y > bottom {
                continue;
            }
            text.draw(list, heading, letter_x, y, |_| s.letter);
        }
        list.set_clip(None);
    }

    fn draw_strip(&self, list: &mut DrawList, text: &mut Text) {
        let s = &self.theme.songs;
        let ui = &self.theme.ui;
        let Some(laid) = &self.laid else { return };
        let browsing = self.query.is_empty();
        let has = |sec: Section| {
            browsing
                && self
                    .groups
                    .iter()
                    .any(|g| g.heading == Heading::Letter(sec))
        };
        let top = self.view_top() - s.grid_right;
        let bottom = self.view_bottom() - s.grid_right;
        let step = (bottom - top) / laid.strip.len().max(1) as f32;
        let x = list.width - s.strip_width;
        for (i, (sec, block)) in laid.strip.iter().enumerate() {
            let ink = if has(*sec) { ui.text } else { ui.text_off };
            let y = top + i as f32 * step + (step - block.height) / 2.0;
            let bx = x + (s.strip_width - s.grid_right - block.width) / 2.0;
            text.draw(list, block, bx, y, |_| ink);
        }
    }

    fn draw_keyboard(&self, list: &mut DrawList, text: &mut Text, hits: &mut Vec<(Hit, Rect)>) {
        let theme = &self.theme;
        let s = &theme.songs;
        let ui = &theme.ui;
        let Some(laid) = &self.laid else { return };
        // It slides in from the left, its side.
        let mark = list.mark();
        let w = &theme.widgets;
        let amount = self.keyboard_appear.amount(w.motion_in);
        for (k, rect) in self.key_rects().into_iter().enumerate() {
            let ok = self.keys_ok[k];
            if ok {
                hits.push((Hit::Focus(Focus::Key(k)), rect));
            }
            let focused = self.focus == Focus::Key(k);
            if focused {
                widgets::focus_ring(list, theme, rect, s.key_radius, 1.0);
            }
            if ok {
                list.rect(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    &Shape::rounded(s.key_fill, s.key_radius),
                );
            }
            let ink = if ok { ui.text } else { ui.text_off };
            let button = match k {
                SPACE_KEY => self.caps.get(Glyph::Action(Action::Search)),
                DELETE_KEY => self.caps.get(Glyph::Action(Action::Back)),
                _ => None,
            };
            let label = &laid.keys[k];
            match button {
                Some(cap) if widgets::key_room(theme, Some(cap)) + label.width < rect.w => {
                    let room = widgets::key_room(theme, Some(cap));
                    let x = rect.x + (rect.w - room - label.width) / 2.0;
                    let mid = rect.y + rect.h / 2.0;
                    let alpha = if ok { 1.0 } else { 0.4 };
                    widgets::key_cap(list, text, theme, cap, (x, mid, KeyOn::Plain), alpha);
                    text.draw(list, label, x + room, mid - label.height / 2.0, |_| ink);
                }
                _ => widgets::centred(list, text, label, rect, ink),
            }
        }
        motion::arrive(list, mark, amount, (-w.motion_distance, 0.0));
    }

    fn draw_header(&self, list: &mut DrawList, text: &mut Text, hits: &mut Vec<(Hit, Rect)>) {
        let theme = &self.theme;
        let s = &theme.songs;
        let ui = &theme.ui;
        let Some(laid) = &self.laid else { return };
        let y = s.header_top;
        let h = s.header_height;
        let mid = y + h / 2.0;
        text.draw(
            list,
            &laid.title,
            s.padding,
            mid - laid.title.height / 2.0,
            |_| ui.text,
        );

        // From the right: the settings button, the count, then the chips
        // leftwards of it.
        let button = s.settings_button;
        let settings = Rect::new(
            list.width - s.padding - button,
            mid - button / 2.0,
            button,
            button,
        );
        hits.push((Hit::Focus(Focus::SettingsButton), settings));
        if self.focus == Focus::SettingsButton {
            widgets::focus_ring(list, theme, settings, s.pill_radius, 1.0);
        }
        let fill = Shape::rounded(s.keys_button_fill, s.pill_radius.min(button / 2.0));
        list.rect(settings.x, settings.y, settings.w, settings.h, &fill);
        draw_sliders_icon(list, settings, s.icon_size, s.icon_line, ui.text);
        let count = self.changing.count.as_ref();
        let count_w = count.map_or(0.0, |c| c.width) + button + s.header_gap;
        if let Some(count) = count {
            let cx = settings.x - s.header_gap - count.width;
            text.draw(list, count, cx, mid - count.height / 2.0, |_| ui.text_soft);
        }
        let chip_ws: Vec<f32> = laid
            .chips
            .iter()
            .map(|c| c.width + 2.0 * s.chip_padding)
            .collect();
        let chips_w = chip_ws.iter().sum::<f32>() + s.chip_gap * (chip_ws.len() as f32 - 1.0);
        let search_x = s.padding + laid.title.width + s.header_gap;
        let room = list.width - s.padding - count_w - s.header_gap * 2.0 - chips_w - search_x;
        let search_w = room.min(s.search_width).max(s.keys_button_width * 4.0);
        let mut chip_x = search_x + search_w + s.header_gap;
        let chip_y = mid - s.chip_height / 2.0;
        for (c, (label, w)) in laid.chips.iter().zip(&chip_ws).enumerate() {
            let rect = Rect::new(chip_x, chip_y, *w, s.chip_height);
            let on = FILTERS[c] == self.filter;
            hits.push((Hit::Focus(Focus::Chip(c)), rect));
            if self.focus == Focus::Chip(c) {
                widgets::focus_ring(list, theme, rect, s.pill_radius, 1.0);
            }
            let (fill, ink) = if on {
                (s.chip_on, s.chip_on_text)
            } else {
                (s.chip_fill, ui.text)
            };
            list.rect(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                &Shape::rounded(fill, s.pill_radius),
            );
            widgets::centred(list, text, label, rect, ink);
            chip_x += w + s.chip_gap;
        }

        // The search field: icon, text or placeholder, "Clear", keyboard button.
        let field = Rect::new(search_x, y, search_w, h);
        hits.push((Hit::Focus(Focus::Search), field));
        if self.focus == Focus::Search {
            widgets::focus_ring(list, theme, field, s.pill_radius, 1.0);
        }
        let mut shape = Shape::rounded(s.search_fill, s.pill_radius);
        if let Some(ring) = s.search_ring.0 {
            shape = shape.with_outline(s.search_ring_width, ring);
        }
        list.rect(field.x, field.y, field.w, field.h, &shape);
        let icon = s.icon_size;
        let ix = field.x + s.chip_padding;
        draw_magnifier(list, (ix, mid - icon / 2.0), icon, s.icon_line, ui.text);
        let text_x = ix + icon + s.chip_gap;
        let keys_rect = Rect::new(
            field.x + field.w - s.keys_button_width - (h - s.keys_button_height) / 2.0,
            mid - s.keys_button_height / 2.0,
            s.keys_button_width,
            s.keys_button_height,
        );
        match &self.changing.query {
            Some(query) => {
                text.draw(list, query, text_x, mid - query.height / 2.0, |_| ui.text);
                if self.keyboard {
                    let caret_h = query.height * 0.8;
                    list.rect(
                        text_x + query.width + s.caret_width,
                        mid - caret_h / 2.0,
                        s.caret_width,
                        caret_h,
                        &Shape::filled(ui.text),
                    );
                }
                let mut cx = keys_rect.x - s.chip_gap - laid.clear.width;
                text.draw(list, &laid.clear, cx, mid - laid.clear.height / 2.0, |_| {
                    ui.text_soft
                });
                // B clears from the songs; on the keyboard it deletes.
                if !self.keyboard
                    && let Some(cap) = self.caps.get(Glyph::Action(Action::Back))
                {
                    cx -= widgets::key_room(theme, Some(cap));
                    widgets::key_cap(list, text, theme, cap, (cx, mid, KeyOn::Plain), 1.0);
                }
            }
            None => {
                // X opens the keyboard.
                if !self.keyboard
                    && let Some(cap) = self.caps.get(Glyph::Action(Action::Search))
                {
                    let cx = keys_rect.x - s.chip_gap - widgets::key_cap_width(theme, cap);
                    widgets::key_cap(list, text, theme, cap, (cx, mid, KeyOn::Plain), 1.0);
                }
                let ink = ui.text_soft;
                text.draw(
                    list,
                    &laid.placeholder,
                    text_x,
                    mid - laid.placeholder.height / 2.0,
                    |_| ink,
                );
            }
        }
        hits.push((Hit::Focus(Focus::KeysButton), keys_rect));
        if self.focus == Focus::KeysButton {
            widgets::focus_ring(list, theme, keys_rect, s.pill_radius, 1.0);
        }
        let fill = if self.keyboard {
            s.chip_on
        } else {
            s.keys_button_fill
        };
        let ink = if self.keyboard {
            s.chip_on_text
        } else {
            ui.text
        };
        list.rect(
            keys_rect.x,
            keys_rect.y,
            keys_rect.w,
            keys_rect.h,
            &Shape::rounded(fill, s.pill_radius),
        );
        draw_keyboard_icon(list, keys_rect, icon, s.icon_line, ink);
    }

    fn draw_footer(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        symbols: Symbols,
        covers: &mut Covers,
    ) {
        let theme = &self.theme;
        let s = &theme.songs;
        let ui = &theme.ui;
        let top = list.height - s.footer_height - s.hints_height;
        list.rect(
            0.0,
            top,
            list.width,
            list.height - top,
            &Shape::filled(s.footer),
        );
        neon::bar_line(list, theme, (0.0, top, list.width, theme.widgets.bar_line));
        let mid = top + s.footer_height / 2.0 + (s.footer_height - s.footer_cover) / 4.0;
        let cover_y = mid - s.footer_cover / 2.0;
        let mut uploads = Vec::new();
        // A newly selected song's details rise a little into place.
        let details = list.mark();
        // With records, one half out of the cover, the text after it.
        let record_room = theme
            .records
            .as_ref()
            .map_or(0.0, |r| r.songs_bar_size / 2.0);
        if let Some(e) = self.selected_entry() {
            let song = &self.entries[e].song;
            let rect = Rect::new(s.padding, cover_y, s.footer_cover, s.footer_cover);
            let slot = song
                .cover
                .as_ref()
                .and_then(|c| covers.slot(&Picture::Cover(c.clone()), &mut uploads));
            if let Some(look) = &theme.records {
                let at = ((rect.x + rect.w, mid), look.songs_bar_size, look.label);
                let label = records::cover(look, slot);
                records::draw(list, look, at, label, self.spin.angle, 1.0);
            }
            match slot {
                Some(slot) => list.cover(
                    (rect.x, rect.y, rect.w, rect.h),
                    slot,
                    s.footer_cover_radius,
                    1.0,
                ),
                None => draw_placeholder(list, text, theme, song, rect),
            }
            if let Some((_, title, artist, meta)) = &self.changing.footer {
                let x = s.padding + s.footer_cover + record_room + s.footer_gap;
                let block_h = title.height + artist.height + meta.height;
                let mut y = mid - block_h / 2.0;
                text.draw(list, title, x, y, |_| ui.text);
                y += title.height;
                text.draw(list, artist, x, y, |_| ui.text_soft);
                y += artist.height;
                text.draw(list, meta, x, y, |_| ui.text_soft);
            }
        }
        list.cover_uploads.extend(uploads);
        let w = &theme.widgets;
        let amount = self.footer_appear.amount(w.motion_in);
        motion::arrive(list, details, amount, (0.0, w.motion_small));
        if let Some(laid) = &self.laid {
            let confirm = self.caps.get(Glyph::Action(Action::Confirm));
            let random = self.caps.get(Glyph::Action(Action::Random));
            let sing_w = laid.sing.width + 2.0 * s.sing_padding + widgets::key_room(theme, confirm);
            let surprise_w =
                laid.surprise.width + 2.0 * s.surprise_padding + widgets::key_room(theme, random);
            let by = mid - s.button_height / 2.0;
            let sing = Rect::new(list.width - s.padding - sing_w, by, sing_w, s.button_height);
            // Sing swells on the preview's beat.
            let grow = s.beat_grow * self.beat;
            let (gw, gh) = (sing.w * grow, sing.h * grow);
            let sing_drawn = Rect::new(
                sing.x - gw / 2.0,
                sing.y - gh / 2.0,
                sing.w + gw,
                sing.h + gh,
            );
            let surprise = Rect::new(
                sing.x - s.button_gap - surprise_w,
                by,
                surprise_w,
                s.button_height,
            );
            let alpha = if self.spots.is_empty() { 0.4 } else { 1.0 };
            if !self.spots.is_empty() {
                self.hits.push((Hit::Surprise, surprise));
                self.hits.push((Hit::Sing, sing));
            }
            widgets::keyed_button(
                list,
                text,
                theme,
                surprise,
                (&laid.surprise, random),
                ButtonKind::Secondary,
                false,
                alpha,
            );
            widgets::keyed_button(
                list,
                text,
                theme,
                sing_drawn,
                (&laid.sing, confirm),
                ButtonKind::Primary,
                false,
                alpha,
            );
            let best = self
                .selected_entry()
                .and_then(|e| self.entries[e].best.as_ref());
            match best {
                Some(best) => {
                    let words = strings::song_best(
                        &strings::points(best.score),
                        &best.name,
                        difficulty_name(best.difficulty),
                    );
                    let style = TextStyle::new(s.footer_score_size, s.item_weight);
                    let block = self.cache.get(text, &words, style);
                    let right = surprise.x - s.footer_gap;
                    let star_h = s.footer_star_size;
                    let total = star_h + s.footer_star_gap + block.height;
                    let top = mid - total / 2.0;
                    text.draw(
                        list,
                        block,
                        right - block.width,
                        top + star_h + s.footer_star_gap,
                        |_| ui.text,
                    );
                    let row = 5.0 * star_h + 4.0 * s.footer_star_gap;
                    draw_stars(
                        list,
                        theme,
                        best,
                        (right - row, top + star_h / 2.0),
                        star_h,
                        s.footer_star_gap,
                    );
                }
                None => {
                    let nx = surprise.x - s.footer_gap - laid.not_sung.width;
                    text.draw(
                        list,
                        &laid.not_sung,
                        nx,
                        mid - laid.not_sung.height / 2.0,
                        |_| ui.text_soft,
                    );
                }
            }
        }
        let hints_mid = list.height - s.hints_height / 2.0;
        self.hints
            .draw_row(list, text, theme, symbols, (s.padding, hints_mid));
    }
}

/// Five stars from `left`, centred on `mid_y`, filled by the score in the
/// difficulty's metal (SPEC section 7).
fn draw_stars(
    list: &mut DrawList,
    theme: &Theme,
    best: &SongBest,
    (left, mid_y): (f32, f32),
    size: f32,
    gap: f32,
) {
    let metal = match best.difficulty {
        Difficulty::Easy => theme.stars.easy,
        Difficulty::Medium => theme.stars.medium,
        Difficulty::Hard => theme.stars.hard,
    };
    for k in 0..5 {
        let fill = (f64::from(best.score) / POINTS_PER_STAR - f64::from(k)).clamp(0.0, 1.0) as f32;
        let cx = left + size / 2.0 + k as f32 * (size + gap);
        list.star(
            (cx, mid_y),
            size,
            fill,
            metal,
            theme.stars.empty,
            (0.0, Rgba::TRANSPARENT),
        );
    }
}

fn difficulty_name(difficulty: Difficulty) -> &'static str {
    match difficulty {
        Difficulty::Easy => strings::tr(strings::DIFFICULTY_EASY),
        Difficulty::Medium => strings::tr(strings::DIFFICULTY_MEDIUM),
        Difficulty::Hard => strings::tr(strings::DIFFICULTY_HARD),
    }
}

/// The entry at list position `at`, from groups and spots.
fn entry_index(groups: &[Group], spots: &[Spot], at: usize) -> Option<usize> {
    let spot = spots.get(at)?;
    let first = spots.iter().position(|s| s.group == spot.group)?;
    groups.get(spot.group)?.items.get(at - first).copied()
}

/// A tile for a song without a cover: a colour picked by the song, and its
/// first letter.
/// A cover in the grid, as drawn: once, or again over its record.
struct Face<'a> {
    song: &'a LibrarySong,
    slot: Option<usize>,
    at: (f32, f32),
    size: f32,
    duet: Option<&'a TextBlock>,
}

/// Where the record behind `face` sits, `slid` 0 (peeking) to 1 (out):
/// centre, diameter and label.
fn record_behind(look: &Records, face: &Face, slid: f32) -> ((f32, f32), f32, f32) {
    let diameter = face.size * look.songs_behind;
    let cover_right = face.at.0 - slid * look.songs_shift + face.size;
    let right = cover_right + look.songs_peek + (look.songs_out - look.songs_peek) * slid;
    let centre = (right - diameter / 2.0, face.at.1 + face.size / 2.0);
    (centre, diameter, look.label)
}

/// A cover with its shadow and Duet label, moved `dx` to the left.
fn draw_face(list: &mut DrawList, text: &mut Text, theme: &Theme, face: &Face, dx: f32) {
    let s = &theme.songs;
    let (x, y) = (face.at.0 - dx, face.at.1);
    let size = face.size;
    if let Some(shadow) = s.cover_shadow.0 {
        let shape = Shape::rounded(shadow, s.cover_radius);
        list.rect(x, y + s.cover_shadow_y, size, size, &shape);
    }
    match face.slot {
        Some(slot) => list.cover((x, y, size, size), slot, s.cover_radius, 1.0),
        None => draw_placeholder(list, text, theme, face.song, Rect::new(x, y, size, size)),
    }
    if face.song.duet
        && let Some(duet) = face.duet
    {
        let w = duet.width + 2.0 * s.duet_padding;
        let dx = x + size - s.duet_inset - w;
        let dy = y + size - s.duet_inset - s.duet_height;
        list.rect(
            dx,
            dy,
            w,
            s.duet_height,
            &Shape::rounded(s.duet_fill, s.duet_radius),
        );
        widgets::centred(
            list,
            text,
            duet,
            Rect::new(dx, dy, w, s.duet_height),
            s.duet_text,
        );
    }
}

fn draw_placeholder(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    song: &LibrarySong,
    rect: Rect,
) {
    let s = &theme.songs;
    let pick = song.hash.bytes().fold(0usize, |a, b| {
        a.wrapping_mul(31).wrapping_add(usize::from(b))
    });
    let fill = s
        .placeholders
        .get(pick % s.placeholders.len().max(1))
        .copied()
        .unwrap_or(theme.ui.card);
    let radius = s.cover_radius.min(rect.w / 4.0);
    list.rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        &Shape::rounded(fill, radius),
    );
    let initial: String = song
        .title
        .chars()
        .find(|c| c.is_alphanumeric())
        .into_iter()
        .collect();
    let size = s.placeholder_size * rect.w / (s.min_cover * 1.15);
    let block = text.layout(&initial, TextStyle::new(size, s.title_weight));
    widgets::centred(list, text, &block, rect, s.placeholder_text);
}

/// A magnifying glass in a square of `size` at `at`.
fn draw_magnifier(list: &mut DrawList, at: (f32, f32), size: f32, line: f32, ink: Rgba) {
    let ring = size * 0.7;
    let ring_shape = Shape::rounded(Rgba::TRANSPARENT, ring / 2.0).with_outline(line, ink);
    list.rect(at.0, at.1, ring, ring, &ring_shape);
    let from = (at.0 + ring * 0.85, at.1 + ring * 0.85);
    list.segment(from, (at.0 + size * 0.95, at.1 + size * 0.95), line, ink);
}

/// Settings: three sliders, each a line with a knob (the design's icon,
/// 22 units square).
fn draw_sliders_icon(list: &mut DrawList, rect: Rect, size: f32, line: f32, ink: Rgba) {
    let k = size / 22.0;
    let x0 = rect.x + (rect.w - size) / 2.0;
    let y0 = rect.y + (rect.h - size) / 2.0;
    let at = |x: f32, y: f32| (x0 + x * k, y0 + y * k);
    for (y, knob, left_end, right_start) in [
        (5.0, 12.0, 9.0, 15.0),
        (11.0, 7.0, 4.0, 10.0),
        (17.0, 14.0, 11.0, 17.0),
    ] {
        list.segment(at(2.0, y), at(left_end, y), line, ink);
        list.segment(at(right_start, y), at(20.0, y), line, ink);
        let r = 2.6 * k;
        let (cx, cy) = at(knob, y);
        let ring = Shape::rounded(Rgba::TRANSPARENT, r + line / 2.0).with_outline(line, ink);
        list.rect(
            cx - r - line / 2.0,
            cy - r - line / 2.0,
            2.0 * r + line,
            2.0 * r + line,
            &ring,
        );
    }
}

/// A keyboard: an outline with two rows of keys and a space bar.
fn draw_keyboard_icon(list: &mut DrawList, rect: Rect, size: f32, line: f32, ink: Rgba) {
    let w = size * 1.1;
    let h = size * 0.75;
    let (x, y) = (rect.x + (rect.w - w) / 2.0, rect.y + (rect.h - h) / 2.0);
    let outline = Shape::rounded(Rgba::TRANSPARENT, line * 1.5).with_outline(line * 0.8, ink);
    list.rect(x, y, w, h, &outline);
    let dot = line * 0.9;
    for row in 0..2 {
        for col in 0..5 {
            let dx = x + w * (0.17 + col as f32 * 0.165) - dot / 2.0;
            let dy = y + h * (0.3 + row as f32 * 0.22) - dot / 2.0;
            list.rect(dx, dy, dot, dot, &Shape::filled(ink));
        }
    }
    list.rect(
        x + w * 0.3,
        y + h * 0.74 - dot / 2.0,
        w * 0.4,
        dot,
        &Shape::filled(ink),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, duet: bool) -> LibrarySong {
        LibrarySong {
            hash: title.to_owned(),
            path: PathBuf::from(format!("/songs/{title}.txt")),
            title: title.to_owned(),
            artist: artist.to_owned(),
            year: Some(2000),
            genre: None,
            language: None,
            edition: None,
            tags: None,
            duet,
            audio: Some(PathBuf::from(format!("/songs/{title}.mp3"))),
            has_video: false,
            cover: None,
            preview_s: 30.0,
            reading: None,
            file_size: 0,
            file_mtime_ms: 0,
        }
    }

    /// Eleven songs: seven fit a row at the design size.
    fn screen() -> SongsScreen {
        let mut s = SongsScreen::new(Theme::clean(), String::new());
        let titles = [
            "Africa",
            "All Star",
            "Alles neu",
            "Angels",
            "Applause",
            "Atemlos",
            "Avalanche",
            "Bad Romance",
            "Bohemian Rhapsody",
            "Cordula Grün",
            "Dancing Queen",
        ];
        let mut songs: Vec<LibrarySong> =
            titles.iter().map(|t| song(t, "Someone", false)).collect();
        songs[10].artist = "ABBA".to_owned();
        songs[8].duet = true;
        s.set_songs(songs, true);
        // As after the first frame at 1280x720.
        s.columns = s.grid().columns;
        s.rebuild(None);
        s
    }

    fn press(s: &mut SongsScreen, action: Action) -> SongsNext {
        s.update(
            &[Press {
                action,
                repeat: false,
            }],
            "",
            0.016,
        )
    }

    fn title(s: &SongsScreen) -> String {
        s.selected_song()
            .map(|x| x.title.clone())
            .unwrap_or_default()
    }

    #[test]
    fn the_grid_moves_by_cover_row_and_letter() {
        let mut s = screen();
        assert_eq!(s.columns, 7);
        assert_eq!(title(&s), "Africa");
        press(&mut s, Action::Right);
        assert_eq!(title(&s), "All Star");
        press(&mut s, Action::Down);
        assert_eq!(title(&s), "Bohemian Rhapsody");
        press(&mut s, Action::NextLetter);
        assert_eq!(title(&s), "Cordula Grün");
        press(&mut s, Action::PreviousLetter);
        assert_eq!(title(&s), "Bad Romance");
        // Up from the first row goes to the search field.
        press(&mut s, Action::Up);
        press(&mut s, Action::Up);
        assert_eq!(s.focus, Focus::Search);
        press(&mut s, Action::Down);
        assert_eq!(s.focus, Focus::Grid);
    }

    #[test]
    fn confirm_sings_the_selected_song() {
        let mut s = screen();
        press(&mut s, Action::Right);
        match press(&mut s, Action::Confirm) {
            SongsNext::Sing(song) => assert_eq!(song.title, "All Star"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_keyboard_types_and_dims_useless_keys() {
        let mut s = screen();
        press(&mut s, Action::Search);
        assert!(s.keyboard);
        assert!(matches!(s.focus, Focus::Key(_)));
        // "Q" finds "Queen" (ABBA's song), "X" finds nothing.
        assert!(s.keys_ok[16]);
        assert!(!s.keys_ok[23]);
        assert!(!s.keys_ok[DELETE_KEY]);
        // Type "da": focus on D, Confirm, then A.
        s.focus = Focus::Key(3);
        press(&mut s, Action::Confirm);
        s.focus = Focus::Key(0);
        press(&mut s, Action::Confirm);
        assert_eq!(s.query, "da");
        assert_eq!(title(&s), "Dancing Queen");
        // B deletes a letter, Y closes the keyboard.
        press(&mut s, Action::Back);
        assert_eq!(s.query, "d");
        press(&mut s, Action::Random);
        assert!(!s.keyboard);
        assert_eq!(s.focus, Focus::Grid);
        // Back with a query clears it.
        press(&mut s, Action::Back);
        assert_eq!(s.query, "");
        assert_eq!(press(&mut s, Action::Back), SongsNext::Quit);
    }

    #[test]
    fn a_real_keyboard_types_anywhere() {
        let mut s = screen();
        s.update(&[], "abba", 0.016);
        assert_eq!(title(&s), "Dancing Queen");
        assert_eq!(
            s.groups[0].heading,
            Heading::Match(crate::search::Group::Artist)
        );
        press(&mut s, Action::Erase);
        assert_eq!(s.query, "abb");
        // "/" is the search key, not a letter.
        s.update(&[], "/", 0.016);
        assert_eq!(s.query, "abb");
    }

    #[test]
    fn filters_switch_with_the_shoulder_buttons() {
        let mut s = screen();
        press(&mut s, Action::NextTab);
        assert_eq!(s.filter, Filter::Duets);
        assert_eq!(title(&s), "Bohemian Rhapsody");
        assert_eq!(s.spots.len(), 1);
        press(&mut s, Action::PreviousTab);
        press(&mut s, Action::PreviousTab);
        assert_eq!(s.filter, Filter::Fresh);
    }

    #[test]
    fn the_preview_waits_a_moment() {
        let mut s = screen();
        assert_eq!(s.preview(), None);
        s.update(&[], "", 0.7);
        let (audio, from) = s.preview().expect("a preview");
        assert!(audio.ends_with("Africa.mp3"));
        assert_eq!(from, 30.0);
        press(&mut s, Action::Right);
        assert_eq!(s.preview(), None);
    }

    #[test]
    fn surprise_picks_a_song_and_rescans_keep_the_selection() {
        let mut s = screen();
        s.update(&[], "zzz", 0.016);
        assert!(s.spots.is_empty());
        press(&mut s, Action::Random);
        assert!(s.query.is_empty());
        let picked = title(&s);
        assert!(!picked.is_empty());
        let songs: Vec<LibrarySong> = s.entries.iter().map(|e| e.song.clone()).collect();
        s.set_songs(songs, true);
        assert_eq!(title(&s), picked);
    }
}
