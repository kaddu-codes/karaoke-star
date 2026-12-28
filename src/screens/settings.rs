//! The settings screen, design `08` and SPEC section 8, "Settings". Opened
//! from the song list with Menu (F10).
//!
//! The screen edits its own copy of `Settings`; the game reads it after
//! every update and applies what changed at once (theme, fullscreen,
//! controller symbols, volumes). Each section has its own reset. Look and
//! Video show a small drawn preview of the singing screen.
//!
//! Microphones opens the mics while it shows, so their levels move as
//! you sing. "Test mics" plays beeps through the speakers like a song and
//! sets each mic's delay from what it heard (`mictest`). Profiles changes the records and sends them to the store
//! thread like the players screen does.

use crate::sound::{self, Cue};
use crate::ui::motion::{self, Appear};
use crate::ui::neon;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use crate::audio::mic::{Heard, Mic};
use crate::audio::mic_clock::song_time_of;
use crate::audio::{Playback, Role};
use crate::gpu::draw::{DrawList, MarkerShape, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::input::glyphs::{Glyph, Symbols as SymbolGlyphs};
use crate::input::repeat::Direction;
use crate::input::{Action, Press};
use crate::library::thumbs::Picture;
use crate::mictest::{self, Report, Step};
use crate::scoring::Difficulty;
use crate::screens::covers::Covers;
use crate::screens::picture_grid::{GridEvent, PictureGrid};
use crate::screens::sing::background::Mode;
use crate::screens::sing::pause::{draw_ask, point_ask};
use crate::screens::sing::view::ScrollSpeed;
use crate::store::records::{Avatar, Profile, ProfileId, Records};
use crate::store::settings::{
    self, Controls, Language, Look, Mics, Settings, Singing, Sound, SparkleLevel, Symbols,
    ThemeName, Video,
};
use crate::store::writer::{Write, Writer};
use crate::strings;
use crate::theme::{Rgba, Theme};
use crate::ui::hints::HintBar;
use crate::ui::name_dialog::{DialogEvent, NameDialog};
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
    /// Show the pictures folder in the system's file browser.
    OpenPictures,
    /// Play `Facts::mic_test_file` and hand it to `start_mic_test`.
    PlayMicTest,
    /// The Wii Remote pointer's setup screen; it comes back through
    /// `set_pointer`.
    WiiSetup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Look,
    Video,
    Sound,
    Microphones,
    Singing,
    Library,
    Profiles,
}

const SECTIONS: [Section; 7] = [
    Section::Look,
    Section::Video,
    Section::Sound,
    Section::Microphones,
    Section::Singing,
    Section::Library,
    Section::Profiles,
];

fn section_name(section: Section) -> &'static str {
    match section {
        Section::Look => strings::tr(strings::SECTION_LOOK),
        Section::Video => strings::tr(strings::SECTION_VIDEO),
        Section::Sound => strings::tr(strings::SECTION_SOUND),
        Section::Microphones => strings::tr(strings::SECTION_MICS),
        Section::Singing => strings::tr(strings::SECTION_SINGING),
        Section::Library => strings::tr(strings::SECTION_LIBRARY),
        Section::Profiles => strings::tr(strings::SECTION_PROFILES),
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
    CoverColors,
    Fullscreen,
    Monitor,
    Output,
    Music,
    Singer,
    SameLoudness,
    Preview,
    PreviewVolume,
    Effects,
    Scoring,
    Speed,
    GuestLevel,
    Folder(usize),
    AddFolder,
    Rescan,
    Symbols,
    Swap,
    WiiSetup,
    Language,
    /// The sensitivity of mic `k` (in `Facts::mics`).
    Mic(usize),
    NoMics,
    MicSwap,
    /// The delay of mic `k` (in `Facts::mics`).
    MicDelay(usize),
    /// The player mic `k` sings as, or off.
    MicPlayer(usize),
    TestMics,
    Profile,
    Rename,
    Picture,
    OwnPictures,
    ProfileLevel,
    DeleteProfile,
    NewProfile,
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
    /// Milliseconds, from 0 to the most, in steps of 5.
    Millis(i32, i32),
    /// Confirm does it.
    Button(&'static str),
    /// Just words.
    Text(String),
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
    /// The open mics' names, as the system lists them; off ones too.
    pub mics: Vec<String>,
    /// Where "Test mics" writes its beeps, in the cache.
    pub mic_test_file: Option<PathBuf>,
    /// What the last test found, by mic name.
    pub mic_reports: std::collections::BTreeMap<String, Report>,
    /// While a test runs: the beeps played so far.
    pub mic_testing: Option<usize>,
    pub mic_test_failed: bool,
    pub people: Vec<Person>,
    /// The one Profiles shows, into `people`.
    pub person: usize,
    /// Pictures in the pictures folder.
    pub pictures: Vec<PathBuf>,
}

/// A profile as Profiles shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub profile: Profile,
    /// Gold, silver and bronze: `Records::star_counts`.
    pub stars: [u32; 3],
}

/// Everyone, for Profiles. Pure.
pub fn people(records: &Records) -> Vec<Person> {
    records
        .profiles
        .iter()
        .map(|p| Person {
            profile: p.clone(),
            stars: records.star_counts(p.id),
        })
        .collect()
}

/// The pictures a profile can have: the animals, then the files in the
/// pictures folder. A file it has that is gone stays on the list. Pure.
fn picture_choices(pictures: &[PathBuf], current: &Avatar) -> Vec<Avatar> {
    let mut out: Vec<Avatar> = (0..crate::avatars::COUNT).map(Avatar::Builtin).collect();
    out.extend(pictures.iter().cloned().map(Avatar::File));
    if !out.contains(current) {
        out.push(current.clone());
    }
    out
}

fn picture_name(avatar: &Avatar) -> String {
    match avatar {
        Avatar::Builtin(n) => {
            strings::tr(strings::ANIMALS.get(*n).copied().unwrap_or("")).to_owned()
        }
        Avatar::File(path) => path
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

/// The picture files in `folder`, sorted; it is made if missing. Runs on a
/// worker thread (rule 4).
fn list_pictures(folder: &Path) -> Vec<PathBuf> {
    let _ = std::fs::create_dir_all(folder);
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_lowercase())
                .is_some_and(|e| ["png", "jpg", "jpeg", "webp", "bmp", "gif"].contains(&e.as_str()))
        })
        .collect();
    out.sort();
    out
}

/// A level meter's fill for a loudness (RMS, 0 to 1): -60 dB is empty and
/// 0 dB full, so quiet voices still move it. Pure.
pub fn meter(level: f32) -> f32 {
    if level <= 0.0 {
        return 0.0;
    }
    ((20.0 * level.log10() + METER_RANGE_DB) / METER_RANGE_DB).clamp(0.0, 1.0)
}

const METER_RANGE_DB: f32 = 60.0;
const DELAY_MOST_MS: i32 = (mictest::MOST_DELAY_S * 1000.0) as i32;
const DELAY_STEP_MS: i32 = 5;

const PERCENT_STEP: i32 = 5;
const DIMMING_MOST: i32 = 80;

fn choice<T: PartialEq + Copy>(options: &[(T, &str)], value: T) -> Control {
    let at = options.iter().position(|(v, _)| *v == value).unwrap_or(0);
    Control::Choice(
        options
            .iter()
            .map(|(_, s)| strings::tr(s).to_owned())
            .collect(),
        at,
    )
}

const THEMES: [(ThemeName, &str); 3] = [
    (ThemeName::Clean, strings::THEME_CLEAN),
    (ThemeName::Arcade, strings::THEME_ARCADE),
    (ThemeName::Jukebox, strings::THEME_JUKEBOX),
];
const SPARKLE_LEVELS: [(SparkleLevel, &str); 3] = [
    (SparkleLevel::Full, strings::SPARKLES_FULL),
    (SparkleLevel::Subtle, strings::SPARKLES_SUBTLE),
    (SparkleLevel::Off, strings::SPARKLES_OFF),
];
const SIZES: [(bool, &str); 2] = [(false, strings::TEXT_NORMAL), (true, strings::TEXT_LARGE)];
const BACKGROUNDS: [(Mode, &str); 4] = [
    (Mode::Video, strings::VIDEO),
    (Mode::Visualiser, strings::VISUALISER),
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
const LANGUAGES: [(Language, &str); 2] = [
    (Language::English, strings::ENGLISH),
    (Language::German, strings::GERMAN),
];
const SYMBOL_SETS: [(Symbols, &str); 6] = [
    (Symbols::Auto, strings::SYMBOLS_AUTO),
    (Symbols::Xbox, strings::SYMBOLS_XBOX),
    (Symbols::PlayStation, strings::SYMBOLS_PLAYSTATION),
    (Symbols::Nintendo, strings::SYMBOLS_NINTENDO),
    (Symbols::Steam, strings::SYMBOLS_STEAM),
    (Symbols::Wii, strings::SYMBOLS_WII),
];

/// A list choice: "Any" or "System" first, then the names. A saved name
/// that isn't there now (unplugged) stays on the list, so it isn't lost.
fn named(first: &str, names: &[String], chosen: &Option<String>) -> Control {
    let mut options = vec![strings::tr(first).to_owned()];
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
        title: tr(title).to_owned(),
        help: tr(help).to_owned(),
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
                RowId::CoverColors,
                COVER_COLORS,
                COVER_COLORS_HELP,
                Control::Switch(s.video.cover_colors),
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
                RowId::SameLoudness,
                SAME_LOUDNESS,
                SAME_LOUDNESS_HELP,
                Control::Switch(s.sound.same_loudness),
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
            row(
                RowId::Effects,
                EFFECTS,
                EFFECTS_HELP,
                Control::Percent(i32::from(s.sound.effects), 100),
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
            out.push(row(
                RowId::WiiSetup,
                WII_POINTER,
                WII_POINTER_HELP,
                Control::Button(SET_UP),
            ));
            out.push(row(
                RowId::Language,
                LANGUAGE,
                "",
                choice(&LANGUAGES, s.controls.language),
            ));
            out
        }
        // What is for all mics first, then each mic's own rows, which are
        // drawn on a card of their own.
        Section::Microphones => {
            let mut out: Vec<Row> = Vec::new();
            if facts.mics.is_empty() {
                out.push(row(
                    RowId::NoMics,
                    NO_MICS_FOUND,
                    NO_MICS_HELP,
                    Control::Text(String::new()),
                ));
            } else {
                let (help, button) = match facts.mic_testing {
                    Some(beep) => (
                        strings::mic_testing(beep, mictest::beeps().len()),
                        strings::TEST_STOP,
                    ),
                    None if facts.mic_test_failed => (
                        strings::tr(strings::MIC_TEST_FAILED).to_owned(),
                        strings::START,
                    ),
                    None => (
                        strings::tr(strings::TEST_MICS_HELP).to_owned(),
                        strings::START,
                    ),
                };
                out.push(row(
                    RowId::TestMics,
                    TEST_MICS,
                    &help,
                    Control::Button(button),
                ));
            }
            // Only two mics of one name need it: nothing else tells them apart.
            let names: Vec<&str> = facts.mics.iter().map(String::as_str).collect();
            let identical = names
                .iter()
                .enumerate()
                .any(|(i, n)| names[..i].contains(n));
            if identical {
                out.push(row(
                    RowId::MicSwap,
                    SWAP_MICS,
                    SWAP_MICS_HELP,
                    Control::Switch(s.mics.swap),
                ));
            }
            let players = s.mics.players(&names);
            for (k, name) in facts.mics.iter().enumerate() {
                let title = players[k].map_or_else(|| name.clone(), |slot| mic_title(slot, name));
                out.push(row(
                    RowId::Mic(k),
                    &title,
                    strings::MIC_SENSITIVITY,
                    Control::Percent(i32::from(s.mics.sensitivity_of(name)), 100),
                ));
                let mut options: Vec<String> = (0..4).map(player).collect();
                options.push(tr(MIC_OFF).to_owned());
                out.push(row(
                    RowId::MicPlayer(k),
                    MIC_PLAYER,
                    MIC_PLAYER_HELP,
                    Control::Choice(options, players[k].unwrap_or(4)),
                ));
                let help = facts.mic_reports.get(name).map_or_else(
                    || strings::tr(strings::NOT_TESTED).to_owned(),
                    strings::mic_report,
                );
                out.push(row(
                    RowId::MicDelay(k),
                    strings::DELAY,
                    &help,
                    Control::Millis(i32::from(s.mics.delay_of(name)), DELAY_MOST_MS),
                ));
            }
            out
        }
        Section::Profiles => {
            let mut out = Vec::new();
            if let Some(person) = facts.people.get(facts.person) {
                let names = facts
                    .people
                    .iter()
                    .map(|p| p.profile.name.clone())
                    .collect();
                out.push(row(
                    RowId::Profile,
                    PROFILE,
                    &star_counts(person.stars),
                    Control::Cycle(names, facts.person),
                ));
                out.push(row(
                    RowId::Rename,
                    NAME,
                    &person.profile.name,
                    Control::Button(RENAME),
                ));
                let choices = picture_choices(&facts.pictures, &person.profile.avatar);
                let at = choices
                    .iter()
                    .position(|a| *a == person.profile.avatar)
                    .unwrap_or(0);
                out.push(row(
                    RowId::Picture,
                    PROFILE_PICTURE,
                    PROFILE_PICTURE_HELP,
                    Control::Cycle(choices.iter().map(picture_name).collect(), at),
                ));
                out.push(row(
                    RowId::ProfileLevel,
                    DIFFICULTY,
                    PROFILE_LEVEL_HELP,
                    choice(&LEVELS, person.profile.difficulty),
                ));
                out.push(row(
                    RowId::DeleteProfile,
                    DELETE_PROFILE,
                    DELETE_PROFILE_HELP,
                    Control::Button(DELETE),
                ));
            }
            out.push(row(
                RowId::NewProfile,
                NEW_PROFILE,
                NEW_PROFILE_HELP,
                Control::Button(ADD),
            ));
            out.push(row(
                RowId::OwnPictures,
                OWN_PICTURES,
                OWN_PICTURES_HELP,
                Control::Button(OPEN_FOLDER),
            ));
            out
        }
    }
}

/// Writes a changed control back into the settings. Pure.
fn store(s: &mut Settings, facts: &Facts, id: RowId, control: &Control) {
    let pick = |c: &Control| match c {
        Control::Choice(_, i) | Control::Cycle(_, i) => *i,
        _ => 0,
    };
    let on = matches!(control, Control::Switch(true));
    let percent = match control {
        Control::Percent(v, _) => (*v).clamp(0, 100) as u8,
        _ => 0,
    };
    let millis = match control {
        Control::Millis(v, _) => (*v).clamp(0, DELAY_MOST_MS) as u16,
        _ => 0,
    };
    let name = |c: &Control| match c {
        Control::Cycle(options, i) if *i > 0 => options.get(*i).cloned(),
        _ => None,
    };
    match id {
        RowId::Theme => s.look.theme = THEMES[pick(control).min(THEMES.len() - 1)].0,
        RowId::Sparkles => {
            s.look.sparkles = SPARKLE_LEVELS[pick(control).min(SPARKLE_LEVELS.len() - 1)].0
        }
        RowId::Large => s.look.large = SIZES[pick(control).min(SIZES.len() - 1)].0,
        RowId::Syllables => s.look.syllables_on_notes = Some(on),
        RowId::Background => {
            s.video.background = BACKGROUNDS[pick(control).min(BACKGROUNDS.len() - 1)].0
        }
        RowId::Dimming => s.video.dimming = Some(percent),
        RowId::CoverColors => s.video.cover_colors = on,
        RowId::Fullscreen => s.video.fullscreen = on,
        RowId::Monitor => s.video.monitor = name(control),
        RowId::Output => s.sound.output = name(control),
        RowId::Music => s.sound.music = percent,
        RowId::Singer => s.sound.original_singer = percent,
        RowId::SameLoudness => s.sound.same_loudness = on,
        RowId::Preview => s.sound.preview = on,
        RowId::PreviewVolume => s.sound.preview_volume = percent,
        RowId::Effects => s.sound.effects = percent,
        RowId::Scoring => s.singing.scoring = on,
        RowId::Speed => s.singing.scroll_speed = SPEEDS[pick(control).min(SPEEDS.len() - 1)].0,
        RowId::GuestLevel => {
            s.singing.guest_difficulty = LEVELS[pick(control).min(LEVELS.len() - 1)].0
        }
        RowId::Symbols => {
            s.controls.symbols = SYMBOL_SETS[pick(control).min(SYMBOL_SETS.len() - 1)].0
        }
        RowId::Swap => s.controls.swap_ab = on,
        RowId::Language => {
            s.controls.language = LANGUAGES[pick(control).min(LANGUAGES.len() - 1)].0
        }
        RowId::Mic(k) => {
            if let Some(name) = facts.mics.get(k) {
                s.mics.sensitivity.insert(name.clone(), percent);
            }
        }
        RowId::MicSwap => s.mics.swap = on,
        RowId::MicPlayer(k) => {
            let names: Vec<&str> = facts.mics.iter().map(String::as_str).collect();
            let at = pick(control);
            s.mics.set_player(&names, k, (at < 4).then_some(at));
        }
        RowId::MicDelay(k) => {
            if let Some(name) = facts.mics.get(k) {
                s.mics.delay.insert(name.clone(), millis);
            }
        }
        // Profiles are records, not settings: `SettingsScreen::change`.
        RowId::Folder(_)
        | RowId::AddFolder
        | RowId::Rescan
        | RowId::WiiSetup
        | RowId::NoMics
        | RowId::TestMics
        | RowId::Profile
        | RowId::Rename
        | RowId::Picture
        | RowId::OwnPictures
        | RowId::ProfileLevel
        | RowId::DeleteProfile
        | RowId::NewProfile => {}
    }
}

/// "Reset section": the section's defaults. The song folders stay.
fn reset(s: &mut Settings, section: Section) {
    match section {
        Section::Look => s.look = Look::default(),
        Section::Video => s.video = Video::default(),
        Section::Sound => s.sound = Sound::default(),
        Section::Singing => s.singing = Singing::default(),
        // The language stays: a reset shouldn't leave you unable to read.
        Section::Library => {
            s.controls = Controls {
                language: s.controls.language,
                ..Controls::default()
            };
        }
        Section::Microphones => s.mics = Mics::default(),
        Section::Profiles => {}
    }
}

/// Left or Right on a control: the new control, or `None` at its end. A
/// list of names or pictures goes round; a switch only takes Confirm.
fn adjusted(control: &Control, by: i32) -> Option<Control> {
    match control {
        Control::Choice(options, i) => {
            let next = ui::step(*i as i32, by, 1, 0, options.len() as i32 - 1)?;
            Some(Control::Choice(options.clone(), next as usize))
        }
        Control::Cycle(options, i) => {
            let n = options.len() as i32;
            let next = (*i as i32 + by).rem_euclid(n.max(1)) as usize;
            (n > 1).then(|| Control::Cycle(options.clone(), next))
        }
        Control::Percent(v, most) => {
            let next = ui::step(*v, by, PERCENT_STEP, 0, *most)?;
            Some(Control::Percent(next, *most))
        }
        Control::Millis(v, most) => {
            let next = ui::step(*v, by, DELAY_STEP_MS, 0, *most)?;
            Some(Control::Millis(next, *most))
        }
        Control::Switch(_) | Control::Button(_) | Control::Text(_) => None,
    }
}

/// Whether Left and Right change this control, so they never move focus
/// away from it.
fn takes_left_right(control: &Control) -> bool {
    match control {
        Control::Choice(..) | Control::Percent(..) | Control::Millis(..) => true,
        Control::Cycle(options, _) => options.len() > 1,
        Control::Switch(_) | Control::Button(_) | Control::Text(_) => false,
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
        Control::Percent(..) | Control::Millis(..) | Control::Button(_) | Control::Text(_) => None,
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
    /// While Microphones shows: every mic, as the system lists them, and
    /// their levels.
    mics: Vec<(Option<usize>, Mic)>,
    /// `Some` while they are open.
    mics_opened: Option<bool>,
    levels: Vec<f32>,
    heard: Vec<Heard>,
    pictures_folder: Option<PathBuf>,
    listing: Option<Receiver<Vec<PathBuf>>>,
    /// Typing a name: for this profile, or a new one.
    dialog: Option<(Option<ProfileId>, NameDialog)>,
    from_keyboard: bool,
    /// "Delete this profile?": `true` when Delete is focused.
    ask: Option<bool>,
    /// Picking the profile's picture from a grid.
    picker: Option<PictureGrid>,
    /// The question coming in, and the section's page.
    ask_appear: Appear,
    page_appear: Appear,
    mic_test: Option<MicTest>,
    /// The first row shown: a long section scrolls to keep focus in view.
    first_row: usize,
    /// Where the question's Cancel and Delete were drawn, for pointing.
    ask_buttons: [Rect; 2],
}

/// "Test mics" under way.
enum MicTest {
    /// The beeps are being written; `true` when they are ready.
    Writing(Receiver<bool>),
    /// They play; what each mic heard, P1 first.
    Playing {
        playback: Playback,
        heard: Vec<Vec<Step>>,
    },
}

impl SettingsScreen {
    /// `pictures_folder`: where own profile pictures go, if there is a
    /// home folder.
    pub fn new(
        theme: Theme,
        settings: Settings,
        facts: Facts,
        (cover, pictures_folder): (Option<PathBuf>, Option<PathBuf>),
    ) -> SettingsScreen {
        let rows = rows(SECTIONS[0], &settings, &facts);
        let mut screen = SettingsScreen {
            theme,
            settings,
            facts,
            section: 0,
            rows,
            focus: Target::Nav(0),
            hints: HintBar::new(&[]),
            laid: None,
            stale: false,
            cover,
            preview_text: TextCache::default(),
            size: (1280.0, 720.0),
            mics: Vec::new(),
            mics_opened: None,
            levels: Vec::new(),
            heard: Vec::new(),
            pictures_folder,
            listing: None,
            dialog: None,
            from_keyboard: false,
            ask: None,
            picker: None,
            ask_appear: Appear::default(),
            page_appear: Appear::default(),
            mic_test: None,
            first_row: 0,
            ask_buttons: [Rect::default(); 2],
        };
        screen.list_pictures();
        screen.set_hints();
        screen
    }

    /// The hints for where focus is: Left and Right only on a control they
    /// change, and Back says where it leads.
    fn set_hints(&mut self) {
        // The picture grid: pick one, or leave it as it was.
        if self.picker.is_some() {
            self.hints.set(&[
                (Glyph::Action(Action::Confirm), strings::HINT_SELECT),
                (Glyph::Action(Action::Back), strings::HINT_BACK),
            ]);
            return;
        }
        let row = match self.focus {
            Target::Row(i) => self.rows.get(i),
            _ => None,
        };
        let mut items = vec![(Glyph::Action(Action::Confirm), strings::HINT_SELECT)];
        if row.is_some_and(|r| takes_left_right(&r.control)) {
            items.push((Glyph::LeftRight, strings::HINT_ADJUST));
        }
        let back = match self.focus {
            Target::Nav(_) => strings::HINT_BACK_TO_SONGS,
            _ => strings::HINT_BACK,
        };
        items.push((Glyph::Action(Action::Back), back));
        items.push((Glyph::Tabs, strings::HINT_SECTION));
        self.hints.set(&items);
    }

    /// Looks in the pictures folder again, on a worker thread.
    fn list_pictures(&mut self) {
        let Some(folder) = self.pictures_folder.clone() else {
            return;
        };
        let (found, listing) = channel();
        let spawned = std::thread::Builder::new()
            .name("pictures".into())
            .spawn(move || {
                let _ = found.send(list_pictures(&folder));
            });
        if spawned.is_ok() {
            self.listing = Some(listing);
        }
    }

    fn wants_mics(&self) -> bool {
        self.current() == Section::Microphones
    }

    /// What the game should do about the mics: `Some(true)` open them
    /// (again, after one was plugged in), `Some(false)` close them.
    /// Microphones has them open while it shows.
    pub fn mic_request(&self) -> Option<bool> {
        let wanted = self.wants_mics().then_some(true);
        (wanted != self.mics_opened).then_some(wanted.is_some())
    }

    /// A mic was plugged in or out: open them all again.
    pub fn forget_mics(&mut self) {
        self.set_mics(Vec::new());
        self.mics_opened = None;
    }

    /// The mics to show, as the system lists them, with the player each
    /// sings as now (the cards show the settings' current choice); empty to
    /// close them.
    pub fn set_mics(&mut self, mics: Vec<(Option<usize>, Mic)>) {
        // Other mics: a test under way means nothing now.
        self.stop_mic_test();
        self.mics_opened = self.wants_mics().then_some(true);
        self.facts.mics = mics.iter().map(|(_, m)| m.info.name.clone()).collect();
        self.levels = vec![0.0; mics.len()];
        self.mics = mics;
        if self.wants_mics() {
            self.refresh();
        }
    }

    /// Something moves: mic levels, or pictures still being looked for.
    pub fn is_animating(&self) -> bool {
        !self.mics.is_empty() || self.listing.is_some() || self.mic_test.is_some()
    }

    /// "Test mics" is under way: no other sounds, the mics would hear them.
    pub fn is_testing(&self) -> bool {
        self.mic_test.is_some() || self.facts.mic_testing.is_some()
    }

    /// The file "Test mics" plays, once it is written.
    pub fn mic_test_file(&self) -> Option<&Path> {
        self.facts.mic_test_file.as_deref()
    }

    /// The beeps play: the mics' results are collected from now on.
    pub fn start_mic_test(&mut self, playback: Playback) {
        playback.set_volume(Role::Music, 1.0);
        self.mic_test = Some(MicTest::Playing {
            playback,
            heard: vec![Vec::new(); self.mics.len()],
        });
        self.facts.mic_testing = Some(0);
        self.facts.mic_test_failed = false;
        self.refresh();
    }

    /// The beeps could not be played (rule 5: said, not a crash).
    pub fn mic_test_failed(&mut self) {
        sound::cue(Cue::Cant);
        self.mic_test = None;
        self.facts.mic_testing = None;
        self.facts.mic_test_failed = true;
        self.refresh();
    }

    fn begin_mic_test(&mut self) {
        let Some(path) = self.facts.mic_test_file.clone() else {
            self.mic_test_failed();
            return;
        };
        // Rule 4: written on a worker thread.
        let (done, ready) = channel();
        let spawned = std::thread::Builder::new()
            .name("mic test".into())
            .spawn(move || {
                let bytes = crate::testsong::wav_bytes(&mictest::samples());
                let written = path
                    .parent()
                    .is_none_or(|dir| std::fs::create_dir_all(dir).is_ok())
                    && std::fs::write(&path, bytes).is_ok();
                let _ = done.send(written);
            });
        if spawned.is_err() {
            self.mic_test_failed();
            return;
        }
        self.mic_test = Some(MicTest::Writing(ready));
        self.facts.mic_reports.clear();
        self.facts.mic_testing = Some(0);
        self.facts.mic_test_failed = false;
        self.refresh();
    }

    fn stop_mic_test(&mut self) {
        if self.mic_test.take().is_some() {
            self.facts.mic_testing = None;
            self.refresh();
        }
    }

    /// Moves the test on: the file is ready, a beep played, or it is over.
    fn step_mic_test(&mut self) -> SettingsNext {
        match &mut self.mic_test {
            None => SettingsNext::Stay,
            Some(MicTest::Writing(ready)) => match ready.try_recv() {
                Ok(true) => {
                    self.mic_test = None;
                    SettingsNext::PlayMicTest
                }
                Ok(false) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.mic_test_failed();
                    SettingsNext::Stay
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => SettingsNext::Stay,
            },
            Some(MicTest::Playing { playback, .. }) => {
                let position = playback.position_s();
                if position >= mictest::length_s() || playback.is_finished() {
                    if let Some(MicTest::Playing { heard, .. }) = self.mic_test.take() {
                        self.finish_mic_test(heard);
                    }
                    return SettingsNext::Stay;
                }
                let played = mictest::beeps()
                    .iter()
                    .filter(|b| b.start_s <= position)
                    .count();
                if self.facts.mic_testing != Some(played) {
                    self.facts.mic_testing = Some(played);
                    self.refresh();
                }
                SettingsNext::Stay
            }
        }
    }

    /// Each mic's report; a mic that heard enough gets its delay.
    fn finish_mic_test(&mut self, heard: Vec<Vec<Step>>) {
        for (name, mut steps) in self.facts.mics.iter().zip(heard) {
            steps.sort_by(|a, b| a.song_s.total_cmp(&b.song_s));
            let report = mictest::analyse(&steps);
            tracing::info!("mic test, {name}: {report:?}");
            if let Some(ms) = report.delay_ms {
                let ms = ((ms.clamp(0, DELAY_MOST_MS) + DELAY_STEP_MS / 2) / DELAY_STEP_MS)
                    * DELAY_STEP_MS;
                self.settings.mics.delay.insert(name.clone(), ms as u16);
            }
            self.facts.mic_reports.insert(name.clone(), report);
        }
        self.facts.mic_testing = None;
        self.refresh();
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
    /// The section's rows, when they don't all fit: for scrolling by
    /// pointing at their edges. Not under a dialog or the picture picker.
    pub fn scroll_area(&self) -> Option<Rect> {
        let (width, height) = self.size;
        let shown = self.rows_shown(height);
        if self.dialog.is_some() || self.ask.is_some() || self.picker.is_some() {
            return None;
        }
        if self.rows.len() <= shown {
            return None;
        }
        let w = &self.theme.widgets;
        let first = self.row_rect(self.first_row, width);
        Some(Rect::new(
            first.x,
            first.y,
            first.w,
            shown as f32 * w.row_height,
        ))
    }

    /// A row up or down, from pointing at the rows' edge; never out of
    /// them.
    pub fn scroll_step(&mut self, down: bool) {
        let last = self.rows.len().saturating_sub(1);
        self.focus = Target::Row(match self.focus {
            Target::Row(i) if down => (i + 1).min(last),
            Target::Row(i) => i.saturating_sub(1),
            _ if down => (self.first_row + self.rows_shown(self.size.1)).min(last),
            _ => self.first_row.saturating_sub(1),
        });
        self.stale = true;
    }

    /// The Wii Remotes were set up.
    pub fn set_pointer(&mut self, setup: settings::PointerSetup) {
        self.settings.controls.pointer = Some(setup);
    }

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

    /// `typed`: text from a real keyboard, for the name dialog.
    pub fn update(
        &mut self,
        presses: &[Press],
        (typed, from_keyboard): (&str, bool),
        records: &mut Records,
        writer: &Writer,
    ) -> SettingsNext {
        self.from_keyboard = from_keyboard;
        // During the test, what the mics hear is timed on the beeps' clock
        // (rule 1), with no delay taken off: the delay is what we measure.
        let clock = match &mut self.mic_test {
            Some(MicTest::Playing { playback, .. }) => {
                Some((playback.position_s(), playback.now_s()))
            }
            _ => None,
        };
        for (i, (_, mic)) in self.mics.iter_mut().enumerate() {
            self.heard.clear();
            mic.take(&mut self.heard);
            if let Some(level) = self.levels.get_mut(i) {
                *level = mic.level();
            }
            if let (Some((position, now)), Some(MicTest::Playing { heard, .. })) =
                (clock, &mut self.mic_test)
                && let Some(steps) = heard.get_mut(i)
            {
                steps.extend(self.heard.iter().map(|h| Step {
                    song_s: song_time_of(h.at_s, now, position, 0.0),
                    midi: h.midi,
                    level: h.level,
                    peak: h.peak,
                }));
            }
        }
        if !self.wants_mics() {
            self.stop_mic_test();
        }
        let tested = self.step_mic_test();
        if tested != SettingsNext::Stay {
            return tested;
        }
        if let Some(listing) = &self.listing
            && let Ok(found) = listing.try_recv()
        {
            self.listing = None;
            if found != self.facts.pictures {
                self.facts.pictures = found;
                self.refresh();
            }
        }
        if let Some((_, dialog)) = &mut self.dialog {
            dialog.typed(typed);
        }
        for press in presses {
            let next = self.handle(*press, records, writer);
            if next != SettingsNext::Stay {
                return next;
            }
        }
        self.set_hints();
        SettingsNext::Stay
    }

    /// The mics hear as loud as their sensitivity says.
    fn tune_mics(&self) {
        for (_, mic) in &self.mics {
            let sensitivity = self.settings.mics.sensitivity_of(&mic.info.name);
            mic.set_min_level(settings::min_level(sensitivity));
        }
    }

    /// Profiles › Picture: the grid of every picture, on the profile's.
    fn open_picker(&mut self) {
        let Some(person) = self.person() else {
            return;
        };
        let choices = picture_choices(&self.facts.pictures, &person.profile.avatar);
        let at = choices
            .iter()
            .position(|a| *a == person.profile.avatar)
            .unwrap_or(0);
        let named = choices
            .into_iter()
            .map(|a| {
                let name = picture_name(&a);
                (a, name)
            })
            .collect();
        let title = strings::tr(strings::PROFILE_PICTURE);
        self.picker = Some(PictureGrid::new(title, named, at, &self.theme));
    }

    fn person(&self) -> Option<&Person> {
        self.facts.people.get(self.facts.person)
    }

    /// Profiles changed in the records: show them again.
    fn people_changed(&mut self, records: &Records, show: Option<ProfileId>) {
        self.facts.people = people(records);
        if let Some(id) = show
            && let Some(i) = self.facts.people.iter().position(|p| p.profile.id == id)
        {
            self.facts.person = i;
        }
        self.facts.person = self
            .facts
            .person
            .min(self.facts.people.len().saturating_sub(1));
        self.refresh();
    }

    /// A profile row changed: into the records and to the store thread.
    fn change(&mut self, id: RowId, control: &Control, records: &mut Records, writer: &Writer) {
        let pick = match control {
            Control::Choice(_, i) | Control::Cycle(_, i) => *i,
            _ => 0,
        };
        if id == RowId::Profile {
            self.facts.person = pick;
            self.refresh();
            return;
        }
        let Some(person) = self.person() else {
            return;
        };
        let choices = picture_choices(&self.facts.pictures, &person.profile.avatar);
        let target = person.profile.id;
        let Some(profile) = records.profiles.iter_mut().find(|p| p.id == target) else {
            return;
        };
        match id {
            RowId::Picture => {
                if let Some(avatar) = choices.get(pick) {
                    profile.avatar = avatar.clone();
                }
            }
            RowId::ProfileLevel => profile.difficulty = LEVELS[pick.min(LEVELS.len() - 1)].0,
            _ => return,
        }
        writer.send(Write::Profile(profile.clone()));
        self.people_changed(records, None);
    }

    fn on_dialog(&mut self, press: Press, records: &mut Records, writer: &Writer) {
        let area = (self.size.0, self.size.1);
        let Some((target, dialog)) = &mut self.dialog else {
            return;
        };
        let name = match dialog.handle(press.action, self.from_keyboard, &self.theme, area) {
            DialogEvent::Stay => return,
            DialogEvent::Cancel => {
                self.dialog = None;
                return;
            }
            DialogEvent::Done(name) => name,
        };
        if let Some(problem) = records.rename_problem(&name, *target) {
            dialog.set_problem(problem);
            return;
        }
        let profile = match *target {
            Some(id) => {
                let Some(profile) = records.profiles.iter_mut().find(|p| p.id == id) else {
                    self.dialog = None;
                    return;
                };
                profile.name = name;
                profile.clone()
            }
            None => {
                let profile = records.new_profile(&name, crate::avatars::COUNT);
                records.profiles.push(profile.clone());
                profile
            }
        };
        writer.send(Write::Profile(profile.clone()));
        self.dialog = None;
        self.people_changed(records, Some(profile.id));
    }

    fn on_ask(&mut self, press: Press, records: &mut Records, writer: &Writer) {
        let Some(yes) = self.ask else {
            return;
        };
        match press.action {
            Action::Left | Action::Right => self.ask = Some(press.action == Action::Right),
            Action::Back | Action::Pause => self.ask = None,
            Action::Confirm => {
                self.ask = None;
                if yes && let Some(id) = self.person().map(|p| p.profile.id) {
                    records.delete_profile(id);
                    writer.send(Write::DeleteProfile(id));
                    self.people_changed(records, None);
                }
            }
            _ => {}
        }
    }

    fn handle(&mut self, press: Press, records: &mut Records, writer: &Writer) -> SettingsNext {
        if self.dialog.is_some() {
            self.on_dialog(press, records, writer);
            return SettingsNext::Stay;
        }
        if self.ask.is_some() {
            self.on_ask(press, records, writer);
            return SettingsNext::Stay;
        }
        if let Some(picker) = &mut self.picker {
            match picker.handle(press.action, &self.theme) {
                GridEvent::Stay => {}
                GridEvent::Cancel => self.picker = None,
                GridEvent::Picked(at) => {
                    self.picker = None;
                    self.change(
                        RowId::Picture,
                        &Control::Cycle(Vec::new(), at),
                        records,
                        writer,
                    );
                }
            }
            return SettingsNext::Stay;
        }
        match press.action {
            // Back goes up a level: from a row to the sections, from the
            // sections to the songs.
            // Back stops a test first.
            Action::Back if self.mic_test.is_some() || self.facts.mic_testing.is_some() => {
                self.stop_mic_test();
            }
            Action::Back => match self.focus {
                Target::Nav(_) => return SettingsNext::Close,
                _ => self.focus = Target::Nav(self.section),
            },
            Action::Pause => return SettingsNext::Close,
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
                        RowId::WiiSetup => return SettingsNext::WiiSetup,
                        RowId::TestMics => {
                            if self.mic_test.is_some() {
                                self.stop_mic_test();
                            } else {
                                self.begin_mic_test();
                            }
                        }
                        RowId::OwnPictures => {
                            // Back from the file browser, the new files show.
                            self.list_pictures();
                            return SettingsNext::OpenPictures;
                        }
                        RowId::Rename => {
                            if let Some(p) = self.person() {
                                let dialog = NameDialog::new(
                                    strings::tr(strings::RENAME),
                                    strings::tr(strings::NAME_HELP),
                                    &p.profile.name,
                                );
                                self.dialog = Some((Some(p.profile.id), dialog));
                            }
                        }
                        RowId::NewProfile => {
                            let dialog = NameDialog::new(
                                strings::tr(strings::NEW_PROFILE),
                                strings::tr(strings::NAME_HELP),
                                "",
                            );
                            self.dialog = Some((None, dialog));
                        }
                        RowId::Picture => self.open_picker(),
                        RowId::DeleteProfile => {
                            self.ask = Some(false);
                            self.ask_appear.restart();
                        }
                        id => {
                            if let Some(control) = confirmed(&row.control) {
                                self.apply(id, &control, records, writer);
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
                    if let Some(control) = adjusted(&row.control, by) {
                        self.apply(row.id, &control, records, writer);
                        return SettingsNext::Stay;
                    }
                    // At the end of a slider or a choice: stays there.
                    if takes_left_right(&row.control) {
                        return SettingsNext::Stay;
                    }
                }
                self.move_focus(direction);
            }
        }
        SettingsNext::Stay
    }

    /// A pointer at `at` (SPEC section 11, Pointing): what is under it
    /// takes focus. Returns what a click there presses: on a control, a
    /// step towards the side clicked, or straight to the option.
    pub fn point(&mut self, at: (f32, f32)) -> Vec<Action> {
        let area = self.size;
        if let Some((_, dialog)) = &mut self.dialog {
            return dialog.point(at, &self.theme, area);
        }
        if self.ask.is_some() {
            return match point_ask(&self.ask_buttons, at) {
                Some(yes) => {
                    self.ask = Some(yes);
                    vec![Action::Confirm]
                }
                None => Vec::new(),
            };
        }
        if let Some(picker) = &mut self.picker {
            return picker.point(at);
        }
        let shown = self.first_row..self.first_row + self.rows_shown(area.1);
        let targets: Vec<(Target, Rect)> = self
            .targets(area.0, area.1)
            .into_iter()
            .filter(|(t, _)| !matches!(t, Target::Row(i) if !shown.contains(i)))
            .collect();
        let Some(target) = ui::hit(&targets, at) else {
            return Vec::new();
        };
        self.focus = target;
        match target {
            // Pointing at a section shows it; there is nothing to click.
            Target::Nav(i) => {
                self.show(i);
                Vec::new()
            }
            Target::Reset | Target::Close => vec![Action::Confirm],
            Target::Row(i) => self.click_row(i, at),
        }
    }

    fn click_row(&self, i: usize, at: (f32, f32)) -> Vec<Action> {
        let Some(row) = self.rows.get(i) else {
            return Vec::new();
        };
        let control = self.control_rect(i, self.size.0);
        if !control.contains(at) {
            return match row.control {
                Control::Switch(_) | Control::Button(_) => vec![Action::Confirm],
                _ => Vec::new(),
            };
        }
        match &row.control {
            Control::Choice(_, value) => {
                let widths: Vec<f32> = (self.laid.as_ref())
                    .and_then(|l| l.rows.get(i))
                    .map(|r| r.2.iter().map(|b| b.width).collect())
                    .unwrap_or_default();
                widgets::segment_rects(&self.theme, control, &widths)
                    .iter()
                    .position(|r| r.contains(at))
                    .map(|to| ui::steps_to(*value, to))
                    .unwrap_or_default()
            }
            Control::Percent(..) | Control::Millis(..) => vec![ui::click_side(control, at.0)],
            // The arrows step; the middle confirms (opens the pictures).
            Control::Cycle(..) => {
                let third = control.w / 3.0;
                if at.0 < control.x + third {
                    vec![Action::Left]
                } else if at.0 > control.x + control.w - third {
                    vec![Action::Right]
                } else {
                    vec![Action::Confirm]
                }
            }
            Control::Switch(_) | Control::Button(_) => vec![Action::Confirm],
            Control::Text(_) => Vec::new(),
        }
    }

    /// A control changed: a setting, or a profile.
    fn apply(&mut self, id: RowId, control: &Control, records: &mut Records, writer: &Writer) {
        if self.current() == Section::Profiles {
            self.change(id, control, records, writer);
        } else {
            store(&mut self.settings, &self.facts, id, control);
            self.tune_mics();
            self.refresh();
        }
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
        self.first_row = 0;
        self.page_appear.restart();
        if let Target::Nav(_) = self.focus {
            self.focus = Target::Nav(i);
        }
        if self.current() == Section::Profiles {
            self.list_pictures();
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
                    Control::Millis(value, _) => {
                        vec![text.layout(&strings::millis(*value), control)]
                    }
                    Control::Text(words) => vec![text.layout(words, control)],
                    Control::Button(label) => vec![text.layout(
                        strings::tr(label),
                        widgets::button_style(&self.theme, ButtonKind::Plain),
                    )],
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
            title: text.layout(
                strings::tr(strings::SETTINGS),
                style(w.title_size, w.title_weight),
            ),
            heading: text.layout(
                section_name(self.current()),
                style(w.heading_size, w.heading_weight),
            ),
            nav: SECTIONS
                .iter()
                .map(|s| text.layout(section_name(*s), style(w.nav_size, w.nav_weight)))
                .collect(),
            reset: text.layout(
                strings::tr(strings::RESET_SECTION),
                widgets::button_style(&self.theme, ButtonKind::Plain),
            ),
            close: text.layout(
                strings::tr(strings::BACK_TO_SONGS),
                widgets::button_style(&self.theme, ButtonKind::Primary),
            ),
            preview_label: text.layout(strings::tr(strings::LIVE_PREVIEW), help_style),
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
        // Profiles has nothing to reset.
        if self.current() != Section::Profiles {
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
        }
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

    /// Where row `i` is, scrolled: rows before `first_row` are above the
    /// list and rows after the last shown below it, so focus still finds
    /// them.
    fn row_rect(&self, i: usize, width: f32) -> Rect {
        let w = &self.theme.widgets;
        let x = w.nav_width + w.content_padding;
        let row_w = w.row_width.min(width - x - w.content_padding);
        let place = i as f32 - self.first_row as f32;
        Rect::new(x, w.rows_top + place * w.row_height, row_w, w.row_height)
    }

    /// How many rows fit between the heading and the hint bar.
    fn rows_shown(&self, height: f32) -> usize {
        let w = &self.theme.widgets;
        let room = height - w.bar_height - w.rows_top;
        ((room / w.row_height).floor() as usize).max(1)
    }

    /// Scrolls just enough to show the focused row.
    fn scroll_to_focus(&mut self, height: f32) {
        let shown = self.rows_shown(height);
        if let Target::Row(i) = self.focus {
            if i < self.first_row {
                self.first_row = i;
            } else if i >= self.first_row + shown {
                self.first_row = i + 1 - shown;
            }
        }
        self.first_row = self.first_row.min(self.rows.len().saturating_sub(shown));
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
        self.scroll_to_focus(list.height);
        let shown = self.first_row..self.first_row + self.rows_shown(list.height);
        let targets = self.targets(list.width, list.height);
        let rect_of = |t: Target| targets.iter().find(|(k, _)| *k == t).map(|(_, r)| *r);
        let theme = &self.theme;
        let ui = &theme.ui;
        let w = &theme.widgets;
        let Some(laid) = &self.laid else { return };
        let bar = HintBar::top(theme, list);

        neon::ground(list, &self.theme);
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

        // A section's page slides in from the right when picked.
        let page = list.mark();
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

        // Each mic's rows on a card with a stripe of its player's colour.
        let names: Vec<&str> = self.facts.mics.iter().map(String::as_str).collect();
        let players = self.settings.mics.players(&names);
        let color_of = |k: usize| {
            players
                .get(k)
                .copied()
                .flatten()
                .map_or(ui.text_soft, |slot| theme.players.colors[slot.min(3)])
        };
        for k in 0..self.facts.mics.len() {
            let mine: Vec<Rect> = self
                .rows
                .iter()
                .enumerate()
                .filter(|(i, r)| {
                    shown.contains(i)
                        && matches!(
                            r.id,
                            RowId::Mic(m) | RowId::MicPlayer(m) | RowId::MicDelay(m) if m == k
                        )
                })
                .map(|(i, _)| self.row_rect(i, list.width))
                .collect();
            let (Some(first), Some(last)) = (mine.first(), mine.last()) else {
                continue;
            };
            let top = first.y;
            let card = Rect::new(
                first.x - w.group_padding,
                top,
                first.w + 2.0 * w.group_padding,
                last.y + last.h - w.group_margin - top,
            );
            list.rect(
                card.x,
                card.y,
                card.w,
                card.h,
                &Shape::rounded(ui.card, w.group_radius),
            );
            let stripe = color_of(k);
            list.rect(
                card.x,
                card.y + w.group_radius,
                w.group_stripe,
                card.h - 2.0 * w.group_radius,
                &Shape::rounded(stripe, w.group_stripe / 2.0),
            );
        }

        for (i, row) in self.rows.iter().enumerate() {
            if !shown.contains(&i) {
                continue;
            }
            let (title, help, parts) = &laid.rows[i];
            let rect = self.row_rect(i, list.width);
            let help = (!row.help.is_empty()).then_some(help);
            if let RowId::MicDelay(_) = row.id {
                widgets::row_text(list, text, theme, rect, (title, help));
            } else if let RowId::Mic(k) = row.id {
                let level = self.levels.get(k).copied().unwrap_or(0.0);
                let sensitivity = match row.control {
                    Control::Percent(v, _) => v.clamp(0, 100) as u8,
                    _ => settings::SENSITIVITY,
                };
                draw_mic_row(
                    list,
                    text,
                    theme,
                    rect,
                    (title, help),
                    (color_of(k), level, sensitivity),
                );
            } else {
                widgets::row(list, text, theme, rect, (title, help));
            }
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
                Control::Percent(value, most) | Control::Millis(value, most) => {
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
                Control::Text(_) => {
                    if let Some(words) = parts.first() {
                        let y = control.y + (control.h - words.height) / 2.0;
                        let x = control.x + control.w - words.width;
                        text.draw(list, words, x, y, |_| ui.text_soft);
                    }
                }
            }
        }

        // Profiles: the profile's picture, when there is room beside the rows.
        if self.current() == Section::Profiles
            && let Some(person) = self.facts.people.get(self.facts.person)
        {
            let x = content_x + w.row_width + w.preview_gap;
            if x + w.portrait_size + w.content_padding <= list.width {
                let mut uploads = Vec::new();
                let slot = covers.slot(&Picture::of(&person.profile.avatar), &mut uploads);
                list.cover_uploads.extend(uploads);
                let side = w.portrait_size;
                list.rect(
                    x,
                    w.preview_top,
                    side,
                    side,
                    &Shape::rounded(ui.card, w.portrait_radius),
                );
                if let Some(slot) = slot {
                    list.cover((x, w.preview_top, side, side), slot, w.portrait_radius, 1.0);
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

        let amount = self.page_appear.amount(w.motion_in);
        motion::arrive(list, page, amount, (w.motion_distance, 0.0));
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

        if let Some((_, dialog)) = &mut self.dialog {
            dialog.draw(list, text, theme, symbols, (list.width, list.height));
        }
        if let Some(picker) = &mut self.picker {
            picker.draw(list, text, theme, covers, (list.width, list.height));
        }
        if let Some(yes) = self.ask {
            let p = &theme.pause;
            // TextBlock isn't Clone: lay the four parts out for this frame.
            let style = |size, weight| TextStyle::new(size, weight);
            let blocks = (
                text.layout(
                    strings::tr(strings::DELETE_PROFILE),
                    style(p.ask_title_size, p.ask_title_weight),
                ),
                text.layout(
                    strings::tr(strings::ASK_DELETE_PROFILE),
                    style(p.ask_text_size, p.button_weight),
                ),
                text.layout(
                    strings::tr(strings::CANCEL),
                    style(p.ask_button_size, p.ask_button_weight),
                ),
                text.layout(
                    strings::tr(strings::DELETE),
                    style(p.ask_button_size, p.ask_button_weight),
                ),
            );
            self.ask_buttons = draw_ask(
                theme,
                list,
                text,
                (&blocks.0, &blocks.1, &blocks.2, &blocks.3),
                (yes, &self.ask_appear),
            );
        }
    }
}

/// A mic's row: its name, a level meter with a mark for how loud a voice
/// must be at this sensitivity, and the help below. Drawn in the player's
/// colour (rule 8), or a soft one for a mic that is off.
fn draw_mic_row(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    rect: Rect,
    (title, help): (&TextBlock, Option<&TextBlock>),
    (color, level, sensitivity): (Rgba, f32, u8),
) {
    let ui = &theme.ui;
    let w = &theme.widgets;
    let height =
        title.height + w.meter_gap + w.meter_height + w.meter_gap + help.map_or(0.0, |h| h.height);
    let mut y = rect.y + (rect.h - height) / 2.0;
    text.draw(list, title, rect.x, y, |_| ui.text);
    y += title.height + w.meter_gap;
    let h = w.meter_height;
    list.rect(
        rect.x,
        y,
        w.meter_width,
        h,
        &Shape::rounded(w.meter_track, h / 2.0),
    );
    let fill = meter(level);
    if fill > 0.0 {
        let fw = (w.meter_width * fill).max(h);
        list.rect(rect.x, y, fw, h, &Shape::rounded(color, h / 2.0));
    }
    let mark_x = rect.x + w.meter_width * meter(settings::min_level(sensitivity));
    list.rect(
        mark_x - w.meter_mark_width / 2.0,
        y - w.meter_gap / 2.0,
        w.meter_mark_width,
        h + w.meter_gap,
        &Shape::filled(w.meter_mark),
    );
    y += h + w.meter_gap;
    if let Some(help) = help {
        text.draw(list, help, rect.x, y, |_| ui.text_soft);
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

/// The visualiser in the preview: its bars, standing still.
fn draw_preview_bars(list: &mut DrawList, theme: &Theme, rect: Rect) {
    const BARS: usize = 24;
    let look = &theme.visualiser;
    let radius = theme.widgets.preview_radius;
    let ground = Shape::rounded(look.ground, radius);
    list.rect(rect.x, rect.y, rect.w, rect.h, &ground);
    let step = rect.w * 0.88 / BARS as f32;
    let floor = rect.y + rect.h * 0.80;
    for i in 0..BARS {
        let part = i as f32 / BARS as f32;
        // Like music: taller at the low end, and uneven.
        let height = (0.50 - 0.25 * part) * (0.65 + 0.35 * (i as f32 * 1.9).sin()) * rect.h;
        let [a, b, c] = look.colors;
        let color = if part < 0.5 {
            a.mixed(b, part * 2.0)
        } else {
            b.mixed(c, part * 2.0 - 1.0)
        };
        let x = rect.x + rect.w * 0.06 + i as f32 * step;
        let bar = Shape::filled(color.faded(0.8 * look.brightness));
        list.rect(x, floor - height, step * 0.78, height, &bar);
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
    let mode = settings.video.background;
    let mut covered = false;
    if mode == Mode::Visualiser {
        draw_preview_bars(list, &theme, rect);
        covered = true;
    } else if mode != Mode::Plain
        && let Some(slot) = cover
    {
        // Video and Picture: the selected song's cover stands in for both.
        let side = rect.h;
        list.cover(
            (rect.x + (rect.w - side) / 2.0, rect.y, side, side),
            slot,
            0.0,
            1.0,
        );
        covered = true;
    }
    if covered {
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
        theme.defaults.syllable_size * k * 1.4,
        theme.defaults.syllable_weight,
    );
    // Drawn over the sung blocks.
    let mut words: Vec<(f32, f32, &str)> = Vec::new();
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
                words.push((x, y, *word));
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
    for (x, y, word) in words {
        let block = cache.get(text, word, syllable_style);
        let ink = theme.defaults.syllable;
        text.draw(list, block, x + bar / 4.0, y - block.height / 2.0, |_| ink);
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
            mics: vec!["USB Mic".to_owned(), "Headset".to_owned()],
            people: people(&records()),
            ..Facts::default()
        };
        let mut s = SettingsScreen::new(Theme::clean(), settings, facts, (None, None));
        s.lay_out(text);
        s
    }

    fn records() -> Records {
        let mut r = Records::default();
        r.profiles.push(r.new_profile("Mika", 8));
        r.profiles.push(r.new_profile("Jo", 8));
        r
    }

    fn send(s: &mut SettingsScreen, text: &mut Text, presses: &[Press]) -> SettingsNext {
        send_to(s, text, presses, &mut records())
    }

    fn send_to(
        s: &mut SettingsScreen,
        text: &mut Text,
        presses: &[Press],
        records: &mut Records,
    ) -> SettingsNext {
        for p in presses {
            let next = s.update(&[*p], ("", false), records, &Writer::none());
            s.lay_out(text);
            if next != SettingsNext::Stay {
                return next;
            }
        }
        SettingsNext::Stay
    }

    #[test]
    fn every_theme_can_be_picked() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        send(&mut s, &mut text, &[press(Action::Right); 3]);
        assert_eq!(s.settings().look.theme, ThemeName::Jukebox);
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
        send(&mut s, &mut text, &[press(Action::Right); 3]);
        assert_eq!(s.settings().video.background, Mode::Plain);
        // Dimming starts at the theme's 50 and stops at 80.
        let mut go = vec![press(Action::Down), press(Action::Right)];
        go.extend([held(Action::Right); 20]);
        send(&mut s, &mut text, &go);
        assert_eq!(s.settings().video.dimming, Some(80));
        // Colours from the cover: on until switched off.
        assert!(s.settings().video.cover_colors);
        let flip = [press(Action::Down), press(Action::Confirm)];
        send(&mut s, &mut text, &flip);
        assert!(!s.settings().video.cover_colors);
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
            &[
                press(Action::PreviousTab),
                press(Action::PreviousTab),
                press(Action::Confirm),
            ],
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
        // Back goes up a level: first to the sections, then to the songs.
        assert_eq!(
            send(&mut s, &mut text, &[press(Action::Back)]),
            SettingsNext::Stay
        );
        assert_eq!(s.focus, Target::Nav(s.section));
        assert_eq!(
            send(&mut s, &mut text, &[press(Action::Back)]),
            SettingsNext::Close
        );
    }

    #[test]
    fn switches_take_only_confirm_and_lists_go_round() {
        let on = Control::Switch(true);
        assert_eq!(adjusted(&on, 1), None);
        assert_eq!(adjusted(&on, -1), None);
        assert_eq!(confirmed(&on), Some(Control::Switch(false)));
        assert!(!takes_left_right(&on));
        let pictures = Control::Cycle(vec!["Fox".into(), "Owl".into(), "Cat".into()], 2);
        let names = |c: Option<Control>| match c {
            Some(Control::Cycle(_, i)) => i,
            _ => usize::MAX,
        };
        assert_eq!(names(adjusted(&pictures, 1)), 0);
        assert_eq!(
            names(adjusted(
                &Control::Cycle(vec!["Fox".into(), "Owl".into()], 0),
                -1
            )),
            1
        );
        assert!(takes_left_right(&pictures));
        // One option: nothing to go round to.
        assert_eq!(adjusted(&Control::Cycle(vec!["System".into()], 0), 1), None);
        // A slider at its end stays focused.
        assert_eq!(adjusted(&Control::Percent(100, 100), 1), None);
        assert!(takes_left_right(&Control::Percent(100, 100)));
    }

    #[test]
    fn right_at_the_end_of_a_slider_keeps_focus_on_it() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        open(&mut s, Section::Sound);
        let music = s
            .rows
            .iter()
            .position(|r| matches!(r.control, Control::Percent(..)))
            .unwrap_or(0);
        s.focus = Target::Row(music);
        send(&mut s, &mut text, &[press(Action::Right); 30]);
        assert_eq!(s.focus, Target::Row(music));
    }

    /// Opens a section by its place in the list.
    fn open(s: &mut SettingsScreen, section: Section) {
        let i = SECTIONS.iter().position(|x| *x == section).unwrap_or(0);
        s.show(i);
        s.focus = Target::Row(0);
    }

    #[test]
    fn a_long_section_scrolls_to_the_focused_row() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        s.facts.mics = ["A", "B", "C", "D"].map(String::from).to_vec();
        open(&mut s, Section::Microphones);
        // Test, and three rows for each of four mics: more than fit.
        assert_eq!(s.rows.len(), 13);
        let shown = s.rows_shown(720.0);
        assert!(shown < 13);
        s.focus = Target::Row(12);
        s.scroll_to_focus(720.0);
        assert_eq!(s.first_row, 13 - shown);
        let w = &s.theme.widgets;
        assert!(s.row_rect(12, 1280.0).y + w.row_height <= 720.0 - w.bar_height);
        s.focus = Target::Row(0);
        s.scroll_to_focus(720.0);
        assert_eq!(s.first_row, 0);
    }

    #[test]
    fn a_mic_test_sets_the_delay_of_each_mic_that_heard_it() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        open(&mut s, Section::Microphones);
        // The USB mic heard the beeps 143 ms late; the headset nothing.
        s.finish_mic_test(vec![mictest::heard_for_tests(0.143, 0.5), Vec::new()]);
        assert_eq!(s.settings().mics.delay_of("USB Mic"), 145);
        assert_eq!(s.settings().mics.delay_of("Headset"), 120);
        let help = |id: RowId| {
            s.rows
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.help.clone())
                .unwrap_or_default()
        };
        assert!(help(RowId::MicDelay(0)).starts_with("Measured 143 ms · in tune"));
        assert!(help(RowId::MicDelay(1)).starts_with("Heard 0 of 12 beeps"));
    }

    #[test]
    fn microphones_set_sensitivity_player_and_delay_by_name() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        open(&mut s, Section::Microphones);
        s.lay_out(&mut text);
        assert_eq!(s.mic_request(), Some(true));
        // Two mics of different names: no swap row.
        assert!(!s.rows.iter().any(|r| r.id == RowId::MicSwap));
        // The facts stand in for open mics. The second's sensitivity goes
        // up, it becomes P1, and its delay goes down 5 ms.
        send(
            &mut s,
            &mut text,
            &[
                press(Action::Down),
                press(Action::Down),
                press(Action::Down),
                press(Action::Down),
                press(Action::Right),
                press(Action::Down),
                press(Action::Left),
                press(Action::Down),
                press(Action::Left),
            ],
        );
        let mics = &s.settings().mics;
        assert_eq!(mics.sensitivity_of("Headset"), 65);
        assert_eq!(mics.sensitivity_of("USB Mic"), 60);
        assert_eq!(mics.delay_of("Headset"), 115);
        assert_eq!(mics.delay_of("USB Mic"), 120);
        assert_eq!(mics.players(&["USB Mic", "Headset"]), [Some(1), Some(0)]);
        // The cards stay where they are and say who they are now.
        let title = |id: RowId| s.rows.iter().find(|r| r.id == id).map(|r| r.title.clone());
        assert_eq!(title(RowId::Mic(0)).as_deref(), Some("P2 · USB Mic"));
        assert_eq!(title(RowId::Mic(1)).as_deref(), Some("P1 · Headset"));
        // Leaving the section closes the mics.
        s.set_mics(Vec::new());
        s.show(0);
        assert_eq!(s.mic_request(), Some(false));
    }

    #[test]
    fn a_mic_turned_off_has_no_player_and_identical_mics_can_be_swapped() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        s.facts.mics = ["USB Mic", "Built-in", "USB Mic"]
            .map(String::from)
            .to_vec();
        open(&mut s, Section::Microphones);
        s.lay_out(&mut text);
        // Test, the swap, then the built-in mic's player row: from P2 Right
        // to P3 (the second USB mic's, which takes P2), P4, then Off.
        let at = |s: &SettingsScreen, id: RowId| s.rows.iter().position(|r| r.id == id);
        assert_eq!(at(&s, RowId::MicSwap), Some(1));
        s.focus = Target::Row(at(&s, RowId::MicPlayer(1)).expect("row"));
        send(&mut s, &mut text, &[press(Action::Right)]);
        let names = ["USB Mic", "Built-in", "USB Mic"];
        assert_eq!(
            s.settings().mics.players(&names),
            [Some(0), Some(2), Some(1)]
        );
        send(
            &mut s,
            &mut text,
            &[press(Action::Right), press(Action::Right)],
        );
        assert_eq!(s.settings().mics.players(&names), [Some(0), None, Some(1)]);
        let title = s
            .rows
            .iter()
            .find(|r| r.id == RowId::Mic(1))
            .map(|r| r.title.clone());
        assert_eq!(title.as_deref(), Some("Built-in"));
        // The swap trades the two USB mics.
        s.focus = Target::Row(1);
        send(&mut s, &mut text, &[press(Action::Confirm)]);
        assert_eq!(s.settings().mics.players(&names), [Some(1), None, Some(0)]);
    }

    #[test]
    fn profiles_change_rename_add_and_delete() {
        let mut text = Text::built_in_only();
        let mut r = records();
        let mut s = screen(&mut text);
        open(&mut s, Section::Profiles);
        s.lay_out(&mut text);
        // Right on Profile shows Jo; Down twice and Right: the next picture.
        send_to(&mut s, &mut text, &[press(Action::Right)], &mut r);
        assert_eq!(s.person().map(|p| p.profile.name.as_str()), Some("Jo"));
        send_to(
            &mut s,
            &mut text,
            &[
                press(Action::Down),
                press(Action::Down),
                press(Action::Right),
            ],
            &mut r,
        );
        assert_eq!(r.profiles[1].avatar, Avatar::Builtin(2));
        // Difficulty: Right makes Jo's Hard.
        send_to(
            &mut s,
            &mut text,
            &[press(Action::Down), press(Action::Right)],
            &mut r,
        );
        assert_eq!(r.profiles[1].difficulty, Difficulty::Hard);
        // Rename: "Mika" is taken; Jo's own name in capitals is fine.
        s.focus = Target::Row(1);
        send_to(&mut s, &mut text, &[press(Action::Confirm)], &mut r);
        assert!(s.dialog.is_some());
        s.update(&[], ("", true), &mut r, &Writer::none());
        if let Some((_, d)) = &mut s.dialog {
            d.name = "mika".to_owned();
        }
        s.update(
            &[press(Action::Confirm)],
            ("", true),
            &mut r,
            &Writer::none(),
        );
        assert!(s.dialog.is_some(), "taken");
        if let Some((_, d)) = &mut s.dialog {
            d.name = "JO".to_owned();
        }
        s.update(
            &[press(Action::Confirm)],
            ("", true),
            &mut r,
            &Writer::none(),
        );
        assert!(s.dialog.is_none());
        assert_eq!(r.profiles[1].name, "JO");
        // Delete asks; Cancel keeps it, Delete takes it.
        let delete = s.rows.iter().position(|row| row.id == RowId::DeleteProfile);
        s.focus = Target::Row(delete.unwrap_or(0));
        send_to(
            &mut s,
            &mut text,
            &[press(Action::Confirm), press(Action::Confirm)],
            &mut r,
        );
        assert_eq!(r.profiles.len(), 2);
        send_to(
            &mut s,
            &mut text,
            &[
                press(Action::Confirm),
                press(Action::Right),
                press(Action::Confirm),
            ],
            &mut r,
        );
        assert_eq!(r.profiles.len(), 1);
        assert_eq!(s.person().map(|p| p.profile.name.as_str()), Some("Mika"));
        // New profile: typed, then selected.
        let new = s.rows.iter().position(|row| row.id == RowId::NewProfile);
        s.focus = Target::Row(new.unwrap_or(0));
        send_to(&mut s, &mut text, &[press(Action::Confirm)], &mut r);
        s.update(&[], ("Lena", true), &mut r, &Writer::none());
        s.update(
            &[press(Action::Confirm)],
            ("", true),
            &mut r,
            &Writer::none(),
        );
        assert_eq!(s.person().map(|p| p.profile.name.as_str()), Some("Lena"));
        assert_eq!(r.profiles.len(), 2);
    }

    #[test]
    fn pictures_are_animals_then_files_and_the_meter_is_in_decibels() {
        let files = vec![PathBuf::from("/p/me.png")];
        let gone = Avatar::File(PathBuf::from("/p/old.jpg"));
        let choices = picture_choices(&files, &gone);
        assert_eq!(choices.len(), crate::avatars::COUNT + 2);
        assert_eq!(picture_name(&choices[0]), "Cat");
        assert_eq!(picture_name(&choices[crate::avatars::COUNT]), "me");
        assert_eq!(choices.last(), Some(&gone));
        assert_eq!(meter(0.0), 0.0);
        assert!((meter(0.001) - 0.0).abs() < 1e-6);
        assert!((meter(0.1) - 2.0 / 3.0).abs() < 1e-4);
        assert_eq!(meter(1.0), 1.0);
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
            &Facts::default(),
            RowId::Output,
            &Control::Cycle(vec!["System".into()], 0),
        );
        assert_eq!(s.sound.output, None);
    }
}
