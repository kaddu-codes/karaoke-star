//! `settings.toml`: what the settings screen (SPEC section 8) changes. Every
//! field has a default, so a file from an older version, or one edited by
//! hand with keys left out, still loads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::input::aim::Calibration;
use crate::input::glyphs::{PadKind, SymbolSetting};
use crate::scoring::Difficulty;
use crate::screens::sing::background::Mode;
use crate::screens::sing::view::ScrollSpeed;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Every song below these folders is in the library.
    pub song_folders: Vec<PathBuf>,
    pub look: Look,
    pub video: Video,
    pub sound: Sound,
    pub singing: Singing,
    pub controls: Controls,
    pub mics: Mics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    English,
    German,
}

/// The Microphones section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mics {
    /// SPEC section 6: how late a mic hears, in ms, for mics without a
    /// delay of their own.
    pub delay_ms: u16,
    /// Delay in ms by mic name: set by hand or by "Test mics".
    pub delay: BTreeMap<String, u16>,
    /// Two mics with the same name trade places. Only their order tells
    /// them apart, so the player chosen for that name can't.
    pub swap: bool,
    /// The player each mic sings as, by name: 1 to 4 for P1 to P4,
    /// `MIC_OFF` for never. Mics not in it take the first free player.
    pub player: BTreeMap<String, u8>,
    /// Sensitivity in percent by mic name; missing ones are `SENSITIVITY`.
    pub sensitivity: BTreeMap<String, u8>,
}

impl Default for Mics {
    fn default() -> Self {
        Mics {
            delay_ms: 120,
            delay: BTreeMap::new(),
            swap: false,
            sensitivity: BTreeMap::new(),
            player: BTreeMap::new(),
        }
    }
}

/// A mic's sensitivity when it has none of its own.
pub const SENSITIVITY: u8 = 60;
/// In `Mics::player`: this mic is never used (a laptop's own, a webcam's).
pub const MIC_OFF: u8 = 0;

impl Mics {
    pub fn sensitivity_of(&self, mic: &str) -> u8 {
        self.sensitivity.get(mic).copied().unwrap_or(SENSITIVITY)
    }

    pub fn delay_of(&self, mic: &str) -> u16 {
        self.delay.get(mic).copied().unwrap_or(self.delay_ms)
    }

    /// The player each of these mics sings as (0 for P1), in the order
    /// given: `None` when it is off, or when all four are taken. A mic gets
    /// the player chosen for its name if that one is free, else the first
    /// free one. Pure.
    pub fn players(&self, names: &[&str]) -> Vec<Option<usize>> {
        let mut order: Vec<usize> = (0..names.len()).collect();
        if self.swap {
            // Before players could be chosen, the swap traded the first two
            // mics whatever their names: kept until a player is chosen.
            let legacy = (self.player.is_empty() && names.len() >= 2).then_some((0, 1));
            if let Some((a, b)) = first_same_names(names).or(legacy) {
                order.swap(a, b);
            }
        }
        let mut out = vec![None; names.len()];
        let mut taken = [false; 4];
        for &i in &order {
            if let Some(&p) = self.player.get(names[i])
                && (1..=4).contains(&p)
                && !taken[usize::from(p) - 1]
            {
                out[i] = Some(usize::from(p) - 1);
                taken[usize::from(p) - 1] = true;
            }
        }
        for &i in &order {
            if out[i].is_some() || self.player.get(names[i]) == Some(&MIC_OFF) {
                continue;
            }
            if let Some(free) = (0..4).find(|&s| !taken[s]) {
                out[i] = Some(free);
                taken[free] = true;
            }
        }
        out
    }

    /// Mic `index` of these sings as `slot` from now on (`None`: off). The
    /// mic that had that player takes this one's old player; the others
    /// keep theirs. Pure.
    pub fn set_player(&mut self, names: &[&str], index: usize, slot: Option<usize>) {
        let now = self.players(names);
        let Some(name) = names.get(index) else {
            return;
        };
        // Everyone stays where they are, so only these two move. A name
        // shared by two mics keeps the first one's player.
        for k in (0..names.len()).rev() {
            if let Some(s) = now[k] {
                self.player.insert(names[k].to_owned(), s as u8 + 1);
            }
        }
        // The one that had the player takes this one's old one. One that
        // shares its name with another can't be pinned apart from it: it
        // takes the first free player instead, which is this one's old one.
        let shared = |k: usize| names.iter().filter(|n| **n == names[k]).count() > 1;
        if let Some(slot) = slot
            && let Some(other) = now.iter().position(|s| *s == Some(slot))
            && other != index
            && !shared(other)
        {
            match now[index] {
                Some(old) => self.player.insert(names[other].to_owned(), old as u8 + 1),
                None => self.player.remove(names[other]),
            };
        }
        let value = slot.map_or(MIC_OFF, |s| s.min(3) as u8 + 1);
        self.player.insert((*name).to_owned(), value);
        // The old swap of two different mics is in the players now.
        if first_same_names(names).is_none() {
            self.swap = false;
        }
    }
}

/// The first two mics with the same name, if any.
fn first_same_names(names: &[&str]) -> Option<(usize, usize)> {
    (0..names.len()).find_map(|a| {
        (a + 1..names.len())
            .find(|&b| names[b] == names[a])
            .map(|b| (a, b))
    })
}

/// How loud a voice must be at this sensitivity (RMS, 0 to 1). The
/// default 60% is the pitch detector's own -40 dB; each 20% more hears
/// voices 10 dB quieter. Pure.
pub fn min_level(sensitivity: u8) -> f32 {
    let steps = (f32::from(SENSITIVITY) - f32::from(sensitivity.min(100))) / 20.0;
    crate::audio::pitch::DEFAULT_MIN_LEVEL * 10f32.powf(steps * 0.5)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeName {
    #[default]
    Clean,
    Arcade,
    Jukebox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SparkleLevel {
    #[default]
    Full,
    Subtle,
    Off,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: ThemeName,
    pub sparkles: SparkleLevel,
    /// "Text and bars: Large".
    pub large: bool,
    /// `None`: the theme's own choice.
    pub syllables_on_notes: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Video {
    pub background: Mode,
    /// The visualiser takes its colours from the song's cover.
    pub cover_colors: bool,
    /// Percent; `None`: the theme's own.
    pub dimming: Option<u8>,
    pub fullscreen: bool,
    /// The monitor's name; `None`: wherever the window opens.
    pub monitor: Option<String>,
}

impl Default for Video {
    fn default() -> Self {
        Video {
            background: Mode::default(),
            cover_colors: true,
            dimming: None,
            fullscreen: false,
            monitor: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    /// The output's name; `None`: the system's choice.
    pub output: Option<String>,
    /// Percent.
    pub music: u8,
    pub original_singer: u8,
    /// Every song played about as loud as the others (`audio::loudness`).
    pub same_loudness: bool,
    pub preview: bool,
    pub preview_volume: u8,
    /// Clicks, the record scratch, applause: percent, 0 is off.
    pub effects: u8,
}

impl Default for Sound {
    fn default() -> Self {
        Sound {
            output: None,
            music: 100,
            original_singer: 100,
            same_loudness: true,
            preview: true,
            preview_volume: 60,
            effects: 70,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Singing {
    pub scoring: bool,
    pub scroll_speed: ScrollSpeed,
    pub guest_difficulty: Difficulty,
}

impl Default for Singing {
    fn default() -> Self {
        Singing {
            scoring: true,
            scroll_speed: ScrollSpeed::Normal,
            guest_difficulty: Difficulty::Medium,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Symbols {
    #[default]
    Auto,
    Xbox,
    PlayStation,
    Nintendo,
    Steam,
    Wii,
}

impl Symbols {
    pub fn setting(self) -> SymbolSetting {
        match self {
            Symbols::Auto => SymbolSetting::Auto,
            Symbols::Xbox => SymbolSetting::Fixed(PadKind::Xbox),
            Symbols::PlayStation => SymbolSetting::Fixed(PadKind::PlayStation),
            Symbols::Nintendo => SymbolSetting::Fixed(PadKind::Nintendo),
            Symbols::Steam => SymbolSetting::Fixed(PadKind::Steam),
            Symbols::Wii => SymbolSetting::Fixed(PadKind::Wii),
        }
    }
}

/// The Wii Remotes' setup: how their aim maps to the window
/// (`Calibration`), from the setup screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PointerSetup {
    pub x_scale: f32,
    pub x_offset: f32,
    pub y_scale: f32,
    pub y_offset: f32,
}

impl PointerSetup {
    pub fn calibration(self) -> Calibration {
        Calibration {
            x_scale: self.x_scale,
            x_offset: self.x_offset,
            y_scale: self.y_scale,
            y_offset: self.y_offset,
        }
    }

    pub fn from_calibration(c: Calibration) -> PointerSetup {
        PointerSetup {
            x_scale: c.x_scale,
            x_offset: c.x_offset,
            y_scale: c.y_scale,
            y_offset: c.y_offset,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Controls {
    pub symbols: Symbols,
    pub swap_ab: bool,
    /// `None` until the Wii Remotes were set up.
    pub pointer: Option<PointerSetup>,
    pub language: Language,
}

impl Controls {
    pub fn calibration(&self) -> Calibration {
        self.pointer
            .map(PointerSetup::calibration)
            .unwrap_or_default()
    }
}

/// A percent setting as a volume from 0 to 1.
pub fn volume(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
}

impl Default for Settings {
    fn default() -> Self {
        let music = directories::UserDirs::new()
            .and_then(|u| u.audio_dir().map(Path::to_path_buf))
            .or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().join("Music")))
            .unwrap_or_else(|| PathBuf::from("Music"));
        Settings {
            song_folders: vec![music.join("UltraStar")],
            look: Look::default(),
            video: Video::default(),
            sound: Sound::default(),
            singing: Singing::default(),
            controls: Controls::default(),
            mics: Mics::default(),
        }
    }
}

impl Settings {
    /// Reads the file. A missing one is written with the defaults, so it can
    /// be edited; a broken one is reported and left alone (rule 5).
    pub fn load(path: &Path) -> Settings {
        match std::fs::read_to_string(path) {
            Ok(text) => match toml::from_str(&text) {
                Ok(settings) => settings,
                Err(error) => {
                    warn!("{} can't be read, using defaults: {error}", path.display());
                    Settings::default()
                }
            },
            Err(_) => {
                let settings = Settings::default();
                match settings.save(path) {
                    Ok(()) => info!("wrote {}", path.display()),
                    Err(error) => warn!("{error:#}"),
                }
                settings
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)
                .with_context(|| format!("could not create {}", folder.display()))?;
        }
        let text = toml::to_string(self).context("could not write the settings")?;
        // Write next to it, then rename: a crash never leaves half a file.
        let partial = path.with_extension("toml.new");
        std::fs::write(&partial, text)
            .with_context(|| format!("could not write {}", partial.display()))?;
        std::fs::rename(&partial, path)
            .with_context(|| format!("could not write {}", path.display()))
    }

    /// Adds a song folder unless it is there already. True if added.
    pub fn add_folder(&mut self, folder: PathBuf) -> bool {
        if self.song_folders.contains(&folder) {
            return false;
        }
        self.song_folders.push(folder);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitivity_moves_the_threshold_by_10_db_per_20_percent() {
        let default = crate::audio::pitch::DEFAULT_MIN_LEVEL;
        assert!((min_level(SENSITIVITY) - default).abs() < 1e-6);
        assert!((min_level(80) - default / 10f32.sqrt()).abs() < 1e-6);
        assert!(min_level(0) > min_level(100));
        assert_eq!(Mics::default().sensitivity_of("any"), SENSITIVITY);
        let mut mics = Mics::default();
        mics.delay.insert("USB".to_owned(), 85);
        assert_eq!((mics.delay_of("USB"), mics.delay_of("other")), (85, 120));
    }

    #[test]
    fn mics_take_free_players_in_order() {
        let mics = Mics::default();
        assert_eq!(
            mics.players(&["Built-in", "USB A", "USB B", "C", "D"]),
            [Some(0), Some(1), Some(2), Some(3), None]
        );
    }

    #[test]
    fn mic_3_can_be_p1_and_mic_2_p2() {
        let names = ["Built-in", "USB A", "USB B"];
        let mut mics = Mics::default();
        mics.set_player(&names, 2, Some(0));
        // Mic 3 takes P1; the built-in one, which had it, takes mic 3's P3.
        assert_eq!(mics.players(&names), [Some(2), Some(1), Some(0)]);
        mics.set_player(&names, 0, None);
        assert_eq!(mics.players(&names), [None, Some(1), Some(0)]);
        // Kept by name: in another order, or with a mic missing, still so.
        assert_eq!(
            mics.players(&["USB B", "Built-in", "USB A"]),
            [Some(0), None, Some(1)]
        );
        assert_eq!(mics.players(&["USB A"]), [Some(1)]);
        // A new mic takes the first free player.
        assert_eq!(
            mics.players(&["Built-in", "USB A", "USB B", "New"]),
            [None, Some(1), Some(0), Some(2)]
        );
        // Turned on again: the first free player, unless chosen.
        mics.set_player(&names, 0, Some(3));
        assert_eq!(mics.players(&names), [Some(3), Some(1), Some(0)]);
    }

    #[test]
    fn an_old_swap_of_two_different_mics_is_kept_until_players_are_chosen() {
        let names = ["Onboard", "USB"];
        let mut mics = Mics {
            swap: true,
            ..Mics::default()
        };
        assert_eq!(mics.players(&names), [Some(1), Some(0)]);
        mics.set_player(&names, 1, Some(1));
        // The onboard mic had P2; choosing P2 for the USB mic trades back.
        assert_eq!(mics.players(&names), [Some(0), Some(1)]);
        assert!(!mics.swap);
    }

    #[test]
    fn an_off_mic_given_a_player_takes_it_from_its_owner() {
        let names = ["A", "B"];
        let mut mics = Mics::default();
        mics.set_player(&names, 1, None);
        assert_eq!(mics.players(&names), [Some(0), None]);
        mics.set_player(&names, 1, Some(0));
        // A has no player to take in return: it takes the first free one.
        assert_eq!(mics.players(&names), [Some(1), Some(0)]);
    }

    #[test]
    fn two_mics_of_one_name_are_told_apart_by_order_and_swapped_by_hand() {
        let names = ["USB Mic", "Other", "USB Mic"];
        let mut mics = Mics::default();
        assert_eq!(mics.players(&names), [Some(0), Some(1), Some(2)]);
        mics.swap = true;
        assert_eq!(mics.players(&names), [Some(2), Some(1), Some(0)]);
        // With their name pinned to P1, the swap decides which one gets it.
        mics.player.insert("USB Mic".to_owned(), 1);
        assert_eq!(mics.players(&names), [Some(2), Some(1), Some(0)]);
        mics.swap = false;
        assert_eq!(mics.players(&names), [Some(0), Some(1), Some(2)]);
    }

    #[test]
    fn saves_and_loads_and_survives_a_broken_file() {
        let dir =
            std::env::temp_dir().join(format!("karaoke-star-settings-{}", std::process::id()));
        let path = dir.join("settings.toml");
        let _ = std::fs::remove_dir_all(&dir);
        // Missing: defaults, written out.
        let first = Settings::load(&path);
        assert_eq!(first, Settings::default());
        assert!(path.exists());
        let mut changed = first;
        assert!(changed.add_folder(PathBuf::from("/songs/more")));
        assert!(!changed.add_folder(PathBuf::from("/songs/more")));
        changed.save(&path).expect("saves");
        assert_eq!(Settings::load(&path), changed);
        std::fs::write(&path, "song_folders = 12").expect("break it");
        assert_eq!(Settings::load(&path), Settings::default());
        // Unknown keys from a newer version don't lose the folders.
        std::fs::write(&path, "song_folders = [\"/x\"]\nlater = true\n").expect("write");
        assert_eq!(Settings::load(&path).song_folders, [PathBuf::from("/x")]);
        // Every section survives a save and a load.
        let mut all = Settings::default();
        all.look.theme = ThemeName::Arcade;
        all.look.sparkles = SparkleLevel::Subtle;
        all.look.syllables_on_notes = Some(true);
        all.video.background = Mode::Plain;
        all.video.cover_colors = false;
        all.video.dimming = Some(35);
        all.video.monitor = Some("HDMI-A-1".to_owned());
        all.sound.output = Some("USB Audio".to_owned());
        all.sound.original_singer = 30;
        all.singing.scoring = false;
        all.singing.scroll_speed = ScrollSpeed::Fast;
        all.singing.guest_difficulty = Difficulty::Hard;
        all.controls.symbols = Symbols::PlayStation;
        all.controls.swap_ab = true;
        all.controls.pointer = Some(PointerSetup {
            x_scale: 0.25,
            x_offset: 0.45,
            y_scale: 0.5,
            y_offset: 0.6,
        });
        all.controls.language = Language::German;
        all.mics.delay_ms = 90;
        all.mics.swap = true;
        all.mics.sensitivity.insert("USB Mic".to_owned(), 80);
        all.mics.player.insert("USB Mic".to_owned(), 3);
        all.mics.player.insert("Built-in".to_owned(), MIC_OFF);
        all.save(&path).expect("saves");
        assert_eq!(Settings::load(&path), all);
        // A section with keys left out keeps their defaults.
        std::fs::write(&path, "[sound]\nmusic = 80\n").expect("write");
        let loaded = Settings::load(&path);
        assert_eq!(loaded.sound.music, 80);
        assert_eq!(loaded.sound.preview_volume, 60);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
