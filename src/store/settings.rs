//! `settings.toml`. Milestone 10 adds the settings screen; until then the
//! song folders are set in the file or with `karaoke-star add-folder`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Every song below these folders is in the library.
    pub song_folders: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        let music = directories::UserDirs::new()
            .and_then(|u| u.audio_dir().map(Path::to_path_buf))
            .or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().join("Music")))
            .unwrap_or_else(|| PathBuf::from("Music"));
        Settings {
            song_folders: vec![music.join("UltraStar")],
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
        let _ = std::fs::remove_dir_all(&dir);
    }
}
