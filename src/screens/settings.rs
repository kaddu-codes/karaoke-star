//! The settings screen, design `08` and SPEC section 8, "Settings". Opened
//! from the song list with Menu (F10).
//!
//! The screen edits its own copy of `Settings`; the game reads it after
//! every update and applies what changed at once (theme, fullscreen,
//! controller symbols, volumes). Each section has its own reset. Look and
//! Video show a small drawn preview of the singing screen.
//!
//! Microphones and Profiles come in milestone 10b.

use std::path::PathBuf;

use crate::gpu::draw::{DrawList, MarkerShape, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::input::glyphs::{Glyph, Symbols as SymbolGlyphs};
use crate::input::repeat::Direction;
use crate::input::{Action, Press};
use crate::library::thumbs::Picture;
use crate::scoring::Difficulty;
use crate::screens::covers::Covers;
use crate::screens::sing::background::Mode;
use crate::screens::sing::view::ScrollSpeed;
use crate::store::settings::{
    Controls, Look, Settings, Singing, Sound, SparkleLevel, Symbols, ThemeName, Video,
};
use crate::strings;
use crate::theme::Theme;
use crate::ui::hints::HintBar;
use crate::ui::text_cache::TextCache;
use crate::ui::widgets::{self, ButtonKind};
use crate::ui::{self as ui, Rect, focus};

/// What the screen wants after an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsNext {
    Stay,
    Close,
    /// Open the system's folder window: the folder comes back through
    /// `SettingsScreen::add_folder`.
    PickFolder,
    /// Look through the song folders again.
    Rescan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Look,
    Video,
    Sound,
    Singing,
    Library,
}

const SECTIONS: [Section; 5] = [
    Section::Look,
    Section::Video,
    Section::Sound,
    Section::Singing,
    Section::Library,
];

fn section_name(section: Section) -> &'static str {
    match section {
        Section::Look => strings::SECTION_LOOK,
        Section::Video => strings::SECTION_VIDEO,
        Section::Sound => strings::SECTION_SOUND,
        Section::Singing => strings::SECTION_SINGING,
        Section::Library => strings::SECTION_LIBRARY,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowId {
    Theme,
    Sparkles,
    Large,
    Syllables,
    Background,
    Dimming,
    Fullscreen,
    Monitor,
    Output,
    Music,
    Singer,
    Preview,
    PreviewVolume,
    Scoring,
    Speed,
    GuestLevel,
    Folder(usize),
    AddFolder,
    Rescan,
    Symbols,
    Swap,
}

#[derive(Debug, Clone, PartialEq)]
enum Control {
    /// Options side by side, one chosen.
    Choice(Vec<String>, usize),
    /// One option shown, Left and Right go through them: for lists of any
    /// length (monitors, outputs).
    Cycle(Vec<String>, usize),
    Switch(bool),
    /// Percent, from 0 to the most, in steps of 5.
    Percent(i32, i32),
    /// Confirm does it.
    Button(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
struct Row {
    id: RowId,
    title: String,
    help: String,
    control: Control,
}

/// What the screen knows about the machine and the library.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub monitors: Vec<String>,
    pub outputs: Vec<String>,
    /// Songs found in each folder, in `song_folders` order.
    pub folder_songs: Vec<usize>,
    /// The theme's own dimming and syllables, for settings left at `None`.
    pub theme_dimming: u8,
    pub theme_syllables: bool,
}

const PERCENT_STEP: i32 = 5;
const DIMMING_MOST: i32 = 80;

fn choice<T: PartialEq + Copy>(options: &[(T, &str)], value: T) -> Control {
    let at = options.iter().position(|(v, _)| *v == value).unwrap_or(0);
    Control::Choice(options.iter().map(|(_, s)| (*s).to_owned()).collect(), at)
}

const THEMES: [(ThemeName, &str); 2] = [
    (ThemeName::Clean, strings::THEME_CLEAN),
    (ThemeName::Arcade, strings::THEME_ARCADE),
];
const SPARKLE_LEVELS: [(SparkleLevel, &str); 3] = [
    (SparkleLevel::Full, strings::SPARKLES_FULL),
    (SparkleLevel::Subtle, strings::SPARKLES_SUBTLE),
    (SparkleLevel::Off, strings::SPARKLES_OFF),
];
const SIZES: [(bool, &str); 2] = [(false, strings::TEXT_NORMAL), (true, strings::TEXT_LARGE)];
const BACKGROUNDS: [(Mode, &str); 3] = [
    (Mode::Video, strings::VIDEO),
    (Mode::Picture, strings::PICTURE),
    (Mode::Plain, strings::PLAIN),
];
const SPEEDS: [(ScrollSpeed, &str); 3] = [
    (ScrollSpeed::Slow, strings::SPEED_SLOW),
    (ScrollSpeed::Normal, strings::SPEED_NORMAL),
    (ScrollSpeed::Fast, strings::SPEED_FAST),
];
const LEVELS: [(Difficulty, &str); 3] = [
    (Difficulty::Easy, strings::DIFFICULTY_EASY),
    (Difficulty::Medium, strings::DIFFICULTY_MEDIUM),
    (Difficulty::Hard, strings::DIFFICULTY_HARD),
];
const SYMBOL_SETS: [(Symbols, &str); 5] = [
    (Symbols::Auto, strings::SYMBOLS_AUTO),
    (Symbols::Xbox, strings::SYMBOLS_XBOX),
    (Symbols::PlayStation, strings::SYMBOLS_PLAYSTATION),
    (Symbols::Nintendo, strings::SYMBOLS_NINTENDO),
    (Symbols::Steam, strings::SYMBOLS_STEAM),
];

/// A list choice: "Any" or "System" first, then the names. A saved name
/// that isn't there now (unplugged) stays on the list, so it isn't lost.
fn named(first: &str, names: &[String], chosen: &Option<String>) -> Control {
    let mut options = vec![first.to_owned()];
    options.extend(names.iter().cloned());
    if let Some(name) = chosen
        && !options.contains(name)
    {
        options.push(name.clone());
    }
    let at = chosen
        .as_ref()
        .and_then(|n| options.iter().position(|o| o == n))
        .unwrap_or(0);
    Control::Cycle(options, at)
}

/// The rows of a section for these settings. Pure.
fn rows(section: Section, s: &Settings, facts: &Facts) -> Vec<Row> {
    use strings::*;
    let row = |id, title: &str, help: &str, control| Row {
        id,
        title: title.to_owned(),
        help: help.to_owned(),
        control,
    };
    match section {
        Section::Look => vec![
            row(
                RowId::Theme,
                THEME,
                THEME_HELP,
                choice(&THEMES, s.look.theme),
            ),
            row(
                RowId::Sparkles,
                SPARKLES,
                SPARKLES_HELP,
                choice(&SPARKLE_LEVELS, s.look.sparkles),
            ),
            row(
                RowId::Large,
                TEXT_SIZE,
                TEXT_SIZE_HELP,
                choice(&SIZES, s.look.large),
            ),
            row(
                RowId::Syllables,
                SYLLABLES,
                SYLLABLES_HELP,
                Control::Switch(s.look.syllables_on_notes.unwrap_or(facts.theme_syllables)),
            ),
        ],
        Section::Video => vec![
            row(
                RowId::Background,
                BACKGROUND,
                BACKGROUND_HELP,
                choice(&BACKGROUNDS, s.video.background),
            ),
            row(
                RowId::Dimming,
                DIMMING,
                DIMMING_HELP,
                Control::Percent(
                    i32::from(s.video.dimming.unwrap_or(facts.theme_dimming)),
                    DIMMING_MOST,
                ),
            ),
            row(
                RowId::Fullscreen,
                FULLSCREEN,
                FULLSCREEN_HELP,
                Control::Switch(s.video.fullscreen),
            ),
            row(
                RowId::Monitor,
                MONITOR,
                MONITOR_HELP,
                named(MONITOR_ANY, &facts.monitors, &s.video.monitor),
            ),
        ],
        Section::Sound => vec![
            row(
                RowId::Output,
                OUTPUT,
                OUTPUT_HELP,
                named(OUTPUT_SYSTEM, &facts.outputs, &s.sound.output),
            ),
            row(
                RowId::Music,
                MUSIC,
                "",
                Control::Percent(i32::from(s.sound.music), 100),
            ),
            row(
                RowId::Singer,
                ORIGINAL_SINGER,
                ORIGINAL_SINGER_HELP,
                Control::Percent(i32::from(s.sound.original_singer), 100),
            ),
            row(
                RowId::Preview,
                PREVIEW,
                PREVIEW_HELP,
                Control::Switch(s.sound.preview),
            ),
            row(
                RowId::PreviewVolume,
                PREVIEW_VOLUME,
                "",
                Control::Percent(i32::from(s.sound.preview_volume), 100),
            ),
        ],
        Section::Singing => vec![
            row(
                RowId::Scoring,
                SCORING,
                SCORING_HELP,
                Control::Switch(s.singing.scoring),
            ),
            row(
                RowId::Speed,
                SCROLL_SPEED,
                SCROLL_SPEED_HELP,
                choice(&SPEEDS, s.singing.scroll_speed),
            ),
            row(
                RowId::GuestLevel,
                GUEST_LEVEL,
                GUEST_LEVEL_HELP,
                choice(&LEVELS, s.singing.guest_difficulty),
            ),
        ],
        Section::Library => {
            let mut out: Vec<Row> = s
                .song_folders
                .iter()
                .enumerate()
                .map(|(i, folder)| {
                    let help = if folder.is_dir() {
                        folder_songs(facts.folder_songs.get(i).copied().unwrap_or(0))
                    } else {
                        FOLDER_MISSING.to_owned()
                    };
                    row(
                        RowId::Folder(i),
                        &folder.display().to_string(),
                        &help,
                        Control::Button(REMOVE),
                    )
                })
                .collect();
            out.push(row(
                RowId::AddFolder,
                ADD_FOLDER,
                ADD_FOLDER_HELP,
                Control::Button(ADD),
            ));
            out.push(row(
                RowId::Rescan,
                RESCAN,
                RESCAN_HELP,
                Control::Button(LOOK_AGAIN),
            ));
            out.push(row(
                RowId::Symbols,
                SYMBOLS,
                SYMBOLS_HELP,
                choice(&SYMBOL_SETS, s.controls.symbols),
            ));
            out.push(row(
                RowId::Swap,
                SWAP_AB,
                SWAP_AB_SETTING_HELP,
                Control::Switch(s.controls.swap_ab),
            ));
            out
        }
    }
}

/// Writes a changed control back into the settings. Pure.
fn store(s: &mut Settings, id: RowId, control: &Control) {
    let pick = |c: &Control| match c {
        Control::Choice(_, i) | Control::Cycle(_, i) => *i,
        _ => 0,
    };
    let on = matches!(control, Control::Switch(true));
    let percent = match control {
        Control::Percent(v, _) => (*v).clamp(0, 100) as u8,
        _ => 0,
    };
    let name = |c: &Control| match c {
        Control::Cycle(options, i) if *i > 0 => options.get(*i).cloned(),
        _ => None,
    };
    match id {
        RowId::Theme => s.look.theme = THEMES[pick(control).min(1)].0,
        RowId::Sparkles => s.look.sparkles = SPARKLE_LEVELS[pick(control).min(2)].0,
        RowId::Large => s.look.large = SIZES[pick(control).min(1)].0,
        RowId::Syllables => s.look.syllables_on_notes = Some(on),
        RowId::Background => s.video.background = BACKGROUNDS[pick(control).min(2)].0,
        RowId::Dimming => s.video.dimming = Some(percent),
        RowId::Fullscreen => s.video.fullscreen = on,
        RowId::Monitor => s.video.monitor = name(control),
        RowId::Output => s.sound.output = name(control),
        RowId::Music => s.sound.music = percent,
        RowId::Singer => s.sound.original_singer = percent,
        RowId::Preview => s.sound.preview = on,
        RowId::PreviewVolume => s.sound.preview_volume = percent,
        RowId::Scoring => s.singing.scoring = on,
        RowId::Speed => s.singing.scroll_speed = SPEEDS[pick(control).min(2)].0,
        RowId::GuestLevel => s.singing.guest_difficulty = LEVELS[pick(control).min(2)].0,
        RowId::Symbols => s.controls.symbols = SYMBOL_SETS[pick(control).min(4)].0,
        RowId::Swap => s.controls.swap_ab = on,
        RowId::Folder(_) | RowId::AddFolder | RowId::Rescan => {}
    }
}

/// "Reset section": the section's defaults. The song folders stay.
fn reset(s: &mut Settings, section: Section) {
    match section {
        Section::Look => s.look = Look::default(),
        Section::Video => s.video = Video::default(),
        Section::Sound => s.sound = Sound::default(),
        Section::Singing => s.singing = Singing::default(),
        Section::Library => s.controls = Controls::default(),
    }
}

/// Left or Right on a control: the new control, or `None` at its end.
fn adjusted(control: &Control, by: i32) -> Option<Control> {
    match control {
        Control::Choice(options, i) => {
            let next = ui::step(*i as i32, by, 1, 0, options.len() as i32 - 1)?;
            Some(Control::Choice(options.clone(), next as usize))
        }
        Control::Cycle(options, i) => {
            let next = ui::step(*i as i32, by, 1, 0, options.len() as i32 - 1)?;
            Some(Control::Cycle(options.clone(), next as usize))
        }
        Control::Switch(on) => (*on != (by > 0)).then_some(Control::Switch(by > 0)),
        Control::Percent(v, most) => {
            let next = ui::step(*v, by, PERCENT_STEP, 0, *most)?;
            Some(Control::Percent(next, *most))
        }
        Control::Button(_) => None,
    }
}

/// Confirm on a control: a switch flips, a choice steps round.
fn confirmed(control: &Control) -> Option<Control> {
    match control {
        Control::Choice(options, i) => Some(Control::Choice(
            options.clone(),
            (i + 1) % options.len().max(1),
        )),
        Control::Cycle(options, i) => Some(Control::Cycle(
            options.clone(),
            (i + 1) % options.len().max(1),
        )),
        Control::Switch(on) => Some(Control::Switch(!on)),
        Control::Percent(..) | Control::Button(_) => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Nav(usize),
    Reset,
    Row(usize),
    Close,
}

struct Laid {
    title: TextBlock,
    heading: TextBlock,
    nav: Vec<TextBlock>,
    reset: TextBlock,
    close: TextBlock,
    preview_label: TextBlock,
    /// Title, help, and the options or value text of each row.
    rows: Vec<(TextBlock, TextBlock, Vec<TextBlock>)>,
}

pub struct SettingsScreen {
    theme: Theme,
    settings: Settings,
    facts: Facts,
    section: usize,
    rows: Vec<Row>,
    focus: Target,
    hints: HintBar,
    laid: Option<Laid>,
    /// The rows changed since `laid` was made.
    stale: bool,
    /// For the preview: the selected song's cover.
    cover: Option<PathBuf>,
    preview_text: TextCache,
    /// The last frame's size: focus moves on that layout.
    size: (f32, f32),
}

impl SettingsScreen {
    pub fn new(
        theme: Theme,
        settings: Settings,
        facts: Facts,
        cover: Option<PathBuf>,
    ) -> SettingsScreen {
        let rows = rows(SECTIONS[0], &settings, &facts);
        SettingsScreen {
            theme,
            settings,
            facts,
            section: 0,
            rows,
            focus: Target::Nav(0),
            hints: HintBar::new(&[
                (Glyph::Action(Action::Confirm), strings::HINT_SELECT),
                (Glyph::LeftRight, strings::HINT_ADJUST),
                (Glyph::Action(Action::Back), strings::HINT_BACK_TO_SONGS),
                (Glyph::Tabs, strings::HINT_SECTION),
            ]),
            laid: None,
            stale: false,
            cover,
            preview_text: TextCache::default(),
            size: (1280.0, 720.0),
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The theme changed (from this screen's own Theme row).
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.facts.theme_dimming = self.theme.defaults.video_dim;
        self.facts.theme_syllables = self.theme.defaults.syllables_on_notes;
        self.preview_text = TextCache::default();
        self.refresh();
    }

    /// New song counts after a scan.
    pub fn set_folder_songs(&mut self, counts: Vec<usize>) {
        if counts != self.facts.folder_songs {
            self.facts.folder_songs = counts;
            self.refresh();
        }
    }

    /// The folder picked in the system's window.
    pub fn add_folder(&mut self, folder: PathBuf) {
        if self.settings.add_folder(folder) {
            self.refresh();
        }
    }

    fn current(&self) -> Section {
        SECTIONS[self.section]
    }

    /// The rows again from the settings, and their text.
    fn refresh(&mut self) {
        // Focus stays on the same row when rows come or go above it (a
        // folder added); a removed row leaves it where it was.
        let focused = match self.focus {
            Target::Row(i) => self.rows.get(i).map(|r| r.id),
            _ => None,
        };
        self.rows = rows(self.current(), &self.settings, &self.facts);
        // Laid out again before the next frame; until then focus moves on
        // the layout as it was drawn.
        self.stale = true;
        if let Some(id) = focused
            && let Some(i) = self.rows.iter().position(|r| r.id == id)
        {
            self.focus = Target::Row(i);
        }
        if let Target::Row(i) = self.focus
            && i >= self.rows.len()
        {
            self.focus = match self.rows.len() {
                0 => Target::Nav(self.section),
                n => Target::Row(n - 1),
            };
        }
    }

    pub fn update(&mut self, presses: &[Press]) -> SettingsNext {
        for press in presses {
            let next = self.handle(*press);
            if next != SettingsNext::Stay {
                return next;
            }
        }
        SettingsNext::Stay
    }

    fn handle(&mut self, press: Press) -> SettingsNext {
        match press.action {
            Action::Back | Action::Pause => return SettingsNext::Close,
            Action::PreviousTab | Action::NextTab => {
                let n = SECTIONS.len();
                let by = if press.action == Action::NextTab {
                    1
                } else {
                    n - 1
                };
                self.show((self.section + by) % n);
            }
            Action::Confirm => match self.focus {
                Target::Nav(_) => {
                    if !self.rows.is_empty() {
                        self.focus = Target::Row(0);
                    }
                }
                Target::Reset => {
                    let section = self.current();
                    reset(&mut self.settings, section);
                    self.refresh();
                }
                Target::Close => return SettingsNext::Close,
                Target::Row(i) => {
                    let Some(row) = self.rows.get(i) else {
                        return SettingsNext::Stay;
                    };
                    match row.id {
                        RowId::Folder(k) => {
                            if k < self.settings.song_folders.len() {
                                self.settings.song_folders.remove(k);
                                self.refresh();
                            }
                        }
                        RowId::AddFolder => return SettingsNext::PickFolder,
                        RowId::Rescan => return SettingsNext::Rescan,
                        id => {
                            if let Some(control) = confirmed(&row.control) {
                                store(&mut self.settings, id, &control);
                                self.refresh();
                            }
                        }
                    }
                }
            },
            action => {
                let Some(direction) = action.direction() else {
                    return SettingsNext::Stay;
                };
                let by = match direction {
                    Direction::Left => -1,
                    Direction::Right => 1,
                    Direction::Up | Direction::Down => 0,
                };
                if by != 0
                    && let Target::Row(i) = self.focus
                    && let Some(row) = self.rows.get(i)
                {
                    let adjustable = !matches!(row.control, Control::Button(_));
                    if let Some(control) = adjusted(&row.control, by) {
                        store(&mut self.settings, row.id, &control);
                        self.refresh();
                        return SettingsNext::Stay;
                    }
                    // Held at the end of a control: stays there.
                    if adjustable && press.repeat {
                        return SettingsNext::Stay;
                    }
                }
                self.move_focus(direction);
            }
        }
        SettingsNext::Stay
    }

    fn move_focus(&mut self, direction: Direction) {
        let targets = self.targets(self.size.0, self.size.1);
        let rects: Vec<Rect> = targets.iter().map(|(_, r)| *r).collect();
        let Some(from) = targets.iter().position(|(t, _)| *t == self.focus) else {
            self.focus = Target::Nav(self.section);
            return;
        };
        if let Some(to) = focus::nearest(&rects, from, direction) {
            self.focus = targets[to].0;
            if let Target::Nav(i) = self.focus {
                self.show(i);
            }
        }
    }

    fn show(&mut self, i: usize) {
        if i == self.section {
            return;
        }
        self.section = i;
        if let Target::Nav(_) = self.focus {
            self.focus = Target::Nav(i);
        }
        self.refresh();
    }
}

// Layout: one function gives every rect, for drawing and for focus.
impl SettingsScreen {
    fn lay_out(&mut self, text: &mut Text) {
        if self.laid.is_some() && !self.stale {
            return;
        }
        self.stale = false;
        text.set_family(&self.theme.font);
        let w = &self.theme.widgets;
        let style = TextStyle::new;
        let control = style(w.control_size, w.control_weight);
        let title_style = style(w.row_title_size, w.row_title_weight);
        let help_style = style(w.row_help_size, w.row_help_weight);
        let x = w.nav_width + w.content_padding;
        let room = w.row_width.min(self.size.0 - x - w.content_padding);
        let rows = self
            .rows
            .iter()
            .map(|row| {
                let parts = match &row.control {
                    Control::Choice(options, _) => {
                        options.iter().map(|o| text.layout(o, control)).collect()
                    }
                    Control::Cycle(options, i) => {
                        let shown = options.get(*i).map_or("", String::as_str);
                        vec![widgets::fitted(text, shown, control, w.segment_width * 0.7)]
                    }
                    Control::Switch(_) => Vec::new(),
                    Control::Percent(value, _) => {
                        vec![text.layout(&strings::percent(*value), control)]
                    }
                    Control::Button(label) => vec![
                        text.layout(label, widgets::button_style(&self.theme, ButtonKind::Plain)),
                    ],
                };
                // A long folder path is cut to fit beside its button.
                let title_room = room - w.segment_width * 0.5;
                (
                    widgets::fitted(text, &row.title, title_style, title_room),
                    text.layout(&row.help, help_style),
                    parts,
                )
            })
            .collect();
        self.laid = Some(Laid {
            title: text.layout(strings::SETTINGS, style(w.title_size, w.title_weight)),
            heading: text.layout(
                section_name(self.current()),
                style(w.heading_size, w.heading_weight),
            ),
            nav: SECTIONS
                .iter()
                .map(|s| text.layout(section_name(*s), style(w.nav_size, w.nav_weight)))
                .collect(),
            reset: text.layout(
                strings::RESET_SECTION,
                widgets::button_style(&self.theme, ButtonKind::Plain),
            ),
            close: text.layout(
                strings::BACK_TO_SONGS,
                widgets::button_style(&self.theme, ButtonKind::Primary),
            ),
            preview_label: text.layout(strings::LIVE_PREVIEW, help_style),
            rows,
        });
    }

    /// Every focusable element and where it is. Needs `lay_out` first.
    fn targets(&self, width: f32, height: f32) -> Vec<(Target, Rect)> {
        let Some(laid) = &self.laid else {
            return Vec::new();
        };
        let w = &self.theme.widgets;
        let mut out = Vec::new();
        let item_w = w.nav_width - 2.0 * w.nav_padding;
        let mut y = w.nav_top + laid.title.height + w.nav_inset;
        for i in 0..SECTIONS.len() {
            out.push((
                Target::Nav(i),
                Rect::new(w.nav_padding, y, item_w, w.nav_item_height),
            ));
            y += w.nav_item_height + w.nav_item_gap;
        }
        let reset_w = widgets::button_width(&self.theme, &laid.reset, ButtonKind::Plain);
        out.push((
            Target::Reset,
            Rect::new(
                width - w.content_padding - reset_w,
                w.content_top,
                reset_w,
                w.control_height,
            ),
        ));
        for i in 0..self.rows.len() {
            out.push((Target::Row(i), self.row_rect(i, width)));
        }
        let close_w = widgets::button_width(&self.theme, &laid.close, ButtonKind::Primary);
        let bar = height - w.bar_height;
        out.push((
            Target::Close,
            Rect::new(
                width - w.bar_padding - close_w,
                bar + (w.bar_height - w.primary_height) / 2.0,
                close_w,
                w.primary_height,
            ),
        ));
        out
    }

    fn row_rect(&self, i: usize, width: f32) -> Rect {
        let w = &self.theme.widgets;
        let x = w.nav_width + w.content_padding;
        let row_w = w.row_width.min(width - x - w.content_padding);
        Rect::new(x, w.rows_top + i as f32 * w.row_height, row_w, w.row_height)
    }

    fn control_rect(&self, i: usize, width: f32) -> Rect {
        let w = &self.theme.widgets;
        let row = self.row_rect(i, width);
        let parts = self.laid.as_ref().and_then(|l| l.rows.get(i)).map(|r| &r.2);
        let (cw, ch) = match (&self.rows[i].control, parts) {
            (Control::Switch(_), _) => (w.switch_width, w.switch_height),
            (Control::Choice(..), Some(parts)) => {
                let labels: f32 = parts.iter().map(|l| l.width).sum();
                let n = parts.len() as f32;
                let needed = labels
                    + n * 2.0 * w.control_padding
                    + 2.0 * w.segment_padding
                    + (n - 1.0) * w.segment_gap;
                (needed.max(w.segment_width), w.control_height)
            }
            (Control::Button(_), Some(parts)) => (
                parts.first().map_or(w.segment_width, |l| {
                    widgets::button_width(&self.theme, l, ButtonKind::Plain)
                }),
                w.control_height,
            ),
            _ => (w.segment_width, w.control_height),
        };
        Rect::new(row.x + row.w - cw, row.y + (row.h - ch) / 2.0, cw, ch)
    }

    pub fn draw(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        symbols: SymbolGlyphs,
        covers: &mut Covers,
    ) {
        if self.size != (list.width, list.height) {
            self.size = (list.width, list.height);
            self.laid = None;
        }
        self.lay_out(text);
        let targets = self.targets(list.width, list.height);
        let rect_of = |t: Target| targets.iter().find(|(k, _)| *k == t).map(|(_, r)| *r);
        let theme = &self.theme;
        let ui = &theme.ui;
        let w = &theme.widgets;
        let Some(laid) = &self.laid else { return };
        let bar = HintBar::top(theme, list);

        list.rect(0.0, 0.0, list.width, list.height, &Shape::filled(ui.ground));
        list.rect(0.0, 0.0, w.nav_width, bar, &Shape::filled(ui.card));
        text.draw(
            list,
            &laid.title,
            w.nav_padding + w.nav_inset,
            w.nav_top,
            |_| ui.text,
        );
        for (i, label) in laid.nav.iter().enumerate() {
            if let Some(rect) = rect_of(Target::Nav(i)) {
                let state = (i == self.section, self.focus == Target::Nav(i));
                widgets::nav_item(list, text, theme, rect, label, state);
            }
        }

        let content_x = w.nav_width + w.content_padding;
        let heading_y = w.content_top + (w.control_height - laid.heading.height) / 2.0;
        text.draw(list, &laid.heading, content_x, heading_y, |_| ui.text);
        if let Some(rect) = rect_of(Target::Reset) {
            let focused = self.focus == Target::Reset;
            widgets::button(
                list,
                text,
                theme,
                rect,
                &laid.reset,
                ButtonKind::Plain,
                focused,
                1.0,
            );
        }

        for (i, row) in self.rows.iter().enumerate() {
            let (title, help, parts) = &laid.rows[i];
            let rect = self.row_rect(i, list.width);
            let help = (!row.help.is_empty()).then_some(help);
            widgets::row(list, text, theme, rect, (title, help));
            let focused = self.focus == Target::Row(i);
            let control = self.control_rect(i, list.width);
            match &row.control {
                Control::Choice(_, value) => {
                    widgets::segmented(list, text, theme, control, parts, (*value, focused));
                }
                Control::Cycle(options, at) => {
                    if let Some(shown) = parts.first() {
                        let ends = (*at > 0, *at + 1 < options.len());
                        draw_cycle(list, text, theme, control, shown, ends, focused);
                    }
                }
                Control::Switch(on) => widgets::switch(list, theme, control, *on, focused),
                Control::Percent(value, most) => {
                    let fraction = *value as f32 / (*most).max(1) as f32;
                    if let Some(value_text) = parts.first() {
                        widgets::slider(
                            list,
                            text,
                            theme,
                            control,
                            (fraction, value_text),
                            focused,
                        );
                    }
                }
                Control::Button(_) => {
                    if let Some(label) = parts.first() {
                        widgets::button(
                            list,
                            text,
                            theme,
                            control,
                            label,
                            ButtonKind::Plain,
                            focused,
                            1.0,
                        );
                    }
                }
            }
        }

        // The live preview, when there is room beside the rows.
        if matches!(self.current(), Section::Look | Section::Video) {
            let x = content_x + w.row_width + w.preview_gap;
            if x + w.preview_width + w.content_padding <= list.width {
                let h = w.preview_width * 9.0 / 16.0;
                let rect = Rect::new(x, w.preview_top, w.preview_width, h);
                let cover = self.cover.as_ref().and_then(|path| {
                    let mut uploads = Vec::new();
                    let slot = covers.slot(&Picture::Cover(path.clone()), &mut uploads);
                    list.cover_uploads.extend(uploads);
                    slot
                });
                draw_preview(
                    list,
                    text,
                    theme,
                    rect,
                    (&self.settings, &self.facts),
                    cover,
                    &mut self.preview_text,
                );
                let label_y = rect.y + rect.h + w.preview_outline + w.preview_label_gap;
                text.draw(list, &laid.preview_label, rect.x, label_y, |_| ui.text_soft);
            }
        }

        self.hints.draw(list, text, theme, symbols);
        if let Some(rect) = rect_of(Target::Close) {
            let focused = self.focus == Target::Close;
            widgets::button(
                list,
                text,
                theme,
                rect,
                &laid.close,
                ButtonKind::Primary,
                focused,
                1.0,
            );
        }
    }
}

/// One option of many, with arrows where Left and Right lead somewhere.
fn draw_cycle(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    rect: Rect,
    shown: &TextBlock,
    (back, on): (bool, bool),
    focused: bool,
) {
    let ui = &theme.ui;
    let w = &theme.widgets;
    if focused {
        widgets::focus_ring(list, theme, rect, w.control_radius, 1.0);
    }
    let well = Shape::rounded(ui.well, w.control_radius);
    list.rect(rect.x, rect.y, rect.w, rect.h, &well);
    widgets::centred(list, text, shown, rect, ui.text);
    // Chevrons: two short strokes each.
    let arm = w.slider_knob / 3.0;
    let mid = rect.y + rect.h / 2.0;
    let stroke = w.focus_width.max(1.0);
    for (show, tip_x, dir) in [
        (back, rect.x + w.control_padding, 1.0),
        (on, rect.x + rect.w - w.control_padding, -1.0),
    ] {
        let ink = if show { ui.text } else { ui.text_off };
        let back_x = tip_x + dir * arm;
        list.segment((back_x, mid - arm), (tip_x, mid), stroke, ink);
        list.segment((tip_x, mid), (back_x, mid + arm), stroke, ink);
    }
}

/// A small drawing of the singing screen with these settings: background,
/// dimming, sparkles, text size and syllables, in the theme's colours. The
/// notes and words are made up (`strings::PREVIEW_*`).
fn draw_preview(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    rect: Rect,
    (settings, facts): (&Settings, &Facts),
    cover: Option<usize>,
    cache: &mut TextCache,
) {
    let w = &theme.widgets;
    let theme = if settings.look.large {
        theme.clone().with_large_text()
    } else {
        theme.clone()
    };
    let sing = &theme.sing;
    let notes = &theme.notes;
    let k = rect.w / 1280.0;
    let radius = w.preview_radius;
    if w.preview_outline > 0.0 {
        let ring = rect.grown(w.preview_outline);
        let shape = Shape::rounded(theme.ui.text, radius + w.preview_outline);
        list.rect(ring.x, ring.y, ring.w, ring.h, &shape);
    }
    list.rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        &Shape::rounded(sing.background, radius),
    );
    // Video and Picture: the selected song's cover stands in for both.
    if settings.video.background != Mode::Plain
        && let Some(slot) = cover
    {
        let side = rect.h;
        list.cover(
            (rect.x + (rect.w - side) / 2.0, rect.y, side, side),
            slot,
            0.0,
            1.0,
        );
        let dim = settings.video.dimming.unwrap_or(facts.theme_dimming);
        let dim = f32::from(dim.min(100)) / 100.0;
        list.rect(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            &Shape::rounded(sing.dim.faded(dim), radius),
        );
    }

    let clip = (rect.x, rect.y, rect.w, rect.h);
    list.set_clip(Some(clip));
    // Two lanes with a few notes each; the second note of the first lane
    // is golden and being hit.
    let lane_h = (sing.lane_bottom - sing.lane_top - sing.lane_gap) / 2.0 * k;
    let bar = notes.bar_height * k;
    let now_x = rect.x + rect.w * 0.25;
    let pattern: [(f32, f32, i32, bool); 6] = [
        (0.20, 0.06, 4, false),
        (0.28, 0.10, 6, true),
        (0.41, 0.05, 3, false),
        (0.49, 0.07, 5, false),
        (0.60, 0.12, 2, false),
        (0.76, 0.08, 4, false),
    ];
    let syllables = settings
        .look
        .syllables_on_notes
        .unwrap_or(facts.theme_syllables);
    let syllable_style = TextStyle::new(
        theme.defaults.syllable_size * k * 2.0,
        theme.defaults.syllable_weight,
    );
    for lane in 0..2 {
        let top = rect.y + sing.lane_top * k + lane as f32 * (lane_h + sing.lane_gap * k);
        let y_of = |step: i32| top + lane_h - (step as f32 + 1.0) * lane_h / 8.0;
        for (n, (start, length, step, golden)) in pattern.iter().enumerate() {
            let golden = *golden && lane == 0;
            let x = rect.x + rect.w * (start + lane as f32 * 0.04);
            let width = rect.w * length;
            let (track, edge) = if golden {
                (notes.gold_track, notes.gold)
            } else {
                (notes.track, notes.edge)
            };
            let y = y_of(*step + lane as i32);
            let shape = Shape::rounded(track, bar / 2.0).with_outline(notes.outline * k, edge);
            list.rect(x, y - bar / 2.0, width, bar, &shape);
            if syllables && let Some(word) = strings::PREVIEW_SYLLABLES.get(n) {
                let block = cache.get(text, word, syllable_style);
                let ink = theme.defaults.syllable;
                text.draw(list, block, x, y - bar / 2.0 - block.height, |_| ink);
            }
        }
        // The singer: a block on the note being hit and the marker.
        let color = theme.players.colors[lane];
        let y = y_of(pattern[1].2 + lane as i32);
        let fill = if lane == 0 { notes.gold } else { color };
        let hit_x = rect.x + rect.w * (pattern[1].0 + lane as f32 * 0.04);
        if now_x > hit_x {
            list.rect(
                hit_x,
                y - bar / 2.0,
                now_x - hit_x,
                bar,
                &Shape::rounded(fill, bar / 2.0),
            );
        }
        list.marker(
            (now_x, y),
            notes.marker_size * k * 1.5,
            MarkerShape::for_slot(lane),
            notes.marker,
            notes.marker_glow * k,
            color,
        );
        // Sparkles from the golden note, as many as the setting gives.
        if lane == 0 {
            let count = match settings.look.sparkles {
                SparkleLevel::Full => 9,
                SparkleLevel::Subtle => 3,
                SparkleLevel::Off => 0,
            };
            let spark = theme.sparkles.max_size * k * 1.5;
            for i in 0..count {
                let angle = i as f32 * 2.3;
                let reach = (6.0 + 3.0 * i as f32) * k * 4.0;
                let color = theme.sparkles.colors[i % theme.sparkles.colors.len().max(1)];
                let shape = Shape::rounded(color, spark / 2.0)
                    .with_glow(theme.sparkles.glow_radius * k, theme.sparkles.glow);
                let (sx, sy) = (now_x + angle.cos() * reach, y + angle.sin() * reach);
                list.rect(sx - spark / 2.0, sy - spark / 2.0, spark, spark, &shape);
            }
        }
    }
    list.rect(
        now_x - notes.now_line_width * k / 2.0,
        rect.y + sing.lane_top * k,
        (notes.now_line_width * k).max(1.0),
        (sing.lane_bottom - sing.lane_top) * k,
        &Shape::filled(notes.now_line),
    );

    // The lyrics: the sung word in P1's colour.
    let lyric = TextStyle::new(theme.lyrics.size * k, theme.lyrics.weight);
    let next = TextStyle::new(theme.lyrics.next_size * k, sing.next_weight);
    let sung_w = cache.get(text, strings::PREVIEW_LYRIC_SUNG, lyric).width;
    let rest_w = cache.get(text, strings::PREVIEW_LYRIC, lyric).width;
    let line_x = rect.x + (rect.w - sung_w - rest_w) / 2.0;
    let line_y = rect.y + sing.line_y * k;
    let p1 = theme.players.colors[0];
    let sung = cache.get(text, strings::PREVIEW_LYRIC_SUNG, lyric);
    text.draw(list, sung, line_x, line_y, |_| p1);
    let rest = cache.get(text, strings::PREVIEW_LYRIC, lyric);
    text.draw(list, rest, line_x + sung_w, line_y, |_| theme.ui.text);
    let next_block = cache.get(text, strings::PREVIEW_NEXT, next);
    let next_x = rect.x + (rect.w - next_block.width) / 2.0;
    text.draw(list, next_block, next_x, rect.y + sing.next_y * k, |_| {
        theme.ui.text_soft
    });
    list.set_clip(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(action: Action) -> Press {
        Press {
            action,
            repeat: false,
        }
    }

    fn held(action: Action) -> Press {
        Press {
            action,
            repeat: true,
        }
    }

    fn screen(text: &mut Text) -> SettingsScreen {
        let settings = Settings {
            song_folders: vec![PathBuf::from("/songs/a"), PathBuf::from("/songs/b")],
            ..Settings::default()
        };
        let facts = Facts {
            monitors: vec!["TV".to_owned(), "Desk".to_owned()],
            outputs: vec!["HDMI".to_owned()],
            folder_songs: vec![12, 3],
            theme_dimming: 50,
            theme_syllables: false,
        };
        let mut s = SettingsScreen::new(Theme::clean(), settings, facts, None);
        s.lay_out(text);
        s
    }

    fn send(s: &mut SettingsScreen, text: &mut Text, presses: &[Press]) -> SettingsNext {
        for p in presses {
            let next = s.update(&[*p]);
            s.lay_out(text);
            if next != SettingsNext::Stay {
                return next;
            }
        }
        SettingsNext::Stay
    }

    #[test]
    fn controls_change_the_settings_and_reset_puts_them_back() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        send(
            &mut s,
            &mut text,
            &[press(Action::Right), press(Action::Right)],
        );
        assert_eq!(s.settings().look.theme, ThemeName::Arcade);
        // Down to sparkles; held right goes to the end and stays there.
        let mut go = vec![press(Action::Down), press(Action::Right)];
        go.extend([held(Action::Right); 5]);
        send(&mut s, &mut text, &go);
        assert_eq!(s.settings().look.sparkles, SparkleLevel::Off);
        assert_eq!(s.focus, Target::Row(1));
        // The switch: Confirm flips it.
        send(
            &mut s,
            &mut text,
            &[
                press(Action::Down),
                press(Action::Down),
                press(Action::Confirm),
            ],
        );
        assert_eq!(s.settings().look.syllables_on_notes, Some(true));
        // Up to "Reset section".
        send(&mut s, &mut text, &[press(Action::Up); 5]);
        assert_eq!(s.focus, Target::Reset);
        send(&mut s, &mut text, &[press(Action::Confirm)]);
        assert_eq!(s.settings().look, Look::default());
    }

    #[test]
    fn video_and_sound_rows_store_their_values() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        send(
            &mut s,
            &mut text,
            &[press(Action::NextTab), press(Action::Confirm)],
        );
        assert_eq!(s.current(), Section::Video);
        send(
            &mut s,
            &mut text,
            &[press(Action::Right), press(Action::Right)],
        );
        assert_eq!(s.settings().video.background, Mode::Plain);
        // Dimming starts at the theme's 50 and stops at 80.
        let mut go = vec![press(Action::Down), press(Action::Right)];
        go.extend([held(Action::Right); 20]);
        send(&mut s, &mut text, &go);
        assert_eq!(s.settings().video.dimming, Some(80));
        // The monitor: "Any", then the names.
        send(
            &mut s,
            &mut text,
            &[
                press(Action::Down),
                press(Action::Down),
                press(Action::Right),
            ],
        );
        assert_eq!(s.settings().video.monitor.as_deref(), Some("TV"));
        send(&mut s, &mut text, &[press(Action::NextTab)]);
        assert_eq!(s.current(), Section::Sound);
        assert!(matches!(s.focus, Target::Row(_)));
    }

    #[test]
    fn folders_are_removed_added_and_scanned() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        send(
            &mut s,
            &mut text,
            &[press(Action::PreviousTab), press(Action::Confirm)],
        );
        assert_eq!(s.current(), Section::Library);
        // Remove the first folder.
        send(&mut s, &mut text, &[press(Action::Confirm)]);
        assert_eq!(s.settings().song_folders, [PathBuf::from("/songs/b")]);
        // Down to "Add a song folder": asks for the system's window.
        assert_eq!(
            send(
                &mut s,
                &mut text,
                &[press(Action::Down), press(Action::Confirm)]
            ),
            SettingsNext::PickFolder
        );
        s.add_folder(PathBuf::from("/songs/c"));
        s.add_folder(PathBuf::from("/songs/c"));
        assert_eq!(s.settings().song_folders.len(), 2);
        assert_eq!(
            send(
                &mut s,
                &mut text,
                &[press(Action::Down), press(Action::Confirm)]
            ),
            SettingsNext::Rescan
        );
        assert_eq!(
            send(&mut s, &mut text, &[press(Action::Back)]),
            SettingsNext::Close
        );
    }

    #[test]
    fn a_missing_output_stays_on_the_list() {
        let control = named("System", &["HDMI".to_owned()], &Some("USB".to_owned()));
        assert_eq!(
            control,
            Control::Cycle(vec!["System".into(), "HDMI".into(), "USB".into()], 2)
        );
        let mut s = Settings::default();
        store(
            &mut s,
            RowId::Output,
            &Control::Cycle(vec!["System".into()], 0),
        );
        assert_eq!(s.sound.output, None);
    }
}
