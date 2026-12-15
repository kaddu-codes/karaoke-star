//! What the app keeps between runs: the settings file and the database.
//! SPEC section 10. Folders follow XDG.

pub mod db;
pub mod records;
pub mod settings;
pub mod writer;

use std::path::PathBuf;

/// Where things live.
#[derive(Debug, Clone)]
pub struct Paths {
    /// `~/.config/karaoke-star/settings.toml`
    pub settings: PathBuf,
    /// `~/.local/share/karaoke-star/karaoke-star.db`
    pub database: PathBuf,
    /// `~/.cache/karaoke-star/`: thumbnails.
    pub cache: PathBuf,
    /// `~/.local/share/karaoke-star/pictures/`: own profile pictures.
    pub pictures: PathBuf,
}

impl Paths {
    /// `None` without a home folder; the app then runs without saving.
    pub fn find() -> Option<Paths> {
        let dirs = directories::ProjectDirs::from("", "", "karaoke-star")?;
        Some(Paths {
            settings: dirs.config_dir().join("settings.toml"),
            database: dirs.data_dir().join("karaoke-star.db"),
            cache: dirs.cache_dir().to_path_buf(),
            pictures: dirs.data_dir().join("pictures"),
        })
    }
}
