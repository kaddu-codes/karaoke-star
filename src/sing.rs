//! `karaoke-star sing <song.txt>`: one song and its results, with mics and
//! difficulties from the command line until player selection exists
//! (milestone 9). The loop itself is the game's (`game.rs`).

use std::path::Path;

use anyhow::Result;
use tracing::warn;

use crate::audio::mic::MicInfo;
use crate::scoring::Difficulty;

/// Which microphones sing, until player selection exists (milestone 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MicChoice {
    /// Every mic except controllers', including ones plugged in later.
    All,
    /// These, by their number in `karaoke-star mics` (from 1), in this
    /// order: the first is P1.
    Numbers(Vec<usize>),
}

impl MicChoice {
    /// Reads `2,3` into `Numbers([2, 3])`.
    pub fn parse(text: &str) -> Option<MicChoice> {
        let numbers: Option<Vec<usize>> = text
            .split(',')
            .map(|part| part.trim().parse().ok().filter(|n| *n >= 1))
            .collect();
        numbers.filter(|n| !n.is_empty()).map(MicChoice::Numbers)
    }
}

/// What `sing` was asked for, until player selection exists (milestone 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingOptions {
    pub mics: MicChoice,
    /// By player slot.
    pub difficulties: [Difficulty; 4],
}

impl Default for SingOptions {
    fn default() -> Self {
        SingOptions {
            mics: MicChoice::All,
            difficulties: [Difficulty::Medium; 4],
        }
    }
}

/// Reads `--mics 2,3` and `--difficulty easy,hard`, in any order. One
/// difficulty is for everyone; a list is by player, Medium for the rest.
pub fn parse_options(args: &[&str]) -> Result<SingOptions, String> {
    let mut options = SingOptions::default();
    let mut rest = args;
    while let [flag, value, more @ ..] = rest {
        match *flag {
            "--mics" => {
                options.mics = MicChoice::parse(value).ok_or("--mics wants numbers like 2,3")?;
            }
            "--difficulty" => {
                let levels: Option<Vec<Difficulty>> =
                    value.split(',').map(Difficulty::parse).collect();
                let levels = levels
                    .filter(|l| !l.is_empty() && l.len() <= 4)
                    .ok_or("--difficulty wants easy, medium or hard, or a list like easy,hard")?;
                options.difficulties = match levels.as_slice() {
                    [one] => [*one; 4],
                    _ => std::array::from_fn(|i| levels.get(i).copied().unwrap_or_default()),
                };
            }
            other => return Err(format!("unknown option {other}")),
        }
        rest = more;
    }
    match rest {
        [] => Ok(options),
        [flag] => Err(format!("{flag} wants a value")),
        _ => Err("unexpected arguments".to_owned()),
    }
}

/// The mics to open at the start.
pub fn chosen(found: &[MicInfo], choice: &MicChoice) -> Vec<MicInfo> {
    match choice {
        MicChoice::All => found
            .iter()
            .filter(|m| !m.is_controller())
            .cloned()
            .collect(),
        MicChoice::Numbers(numbers) => numbers
            .iter()
            .filter_map(|n| {
                let found = found.get(n - 1).cloned();
                if found.is_none() {
                    warn!("there is no microphone {n}; see `karaoke-star mics`");
                }
                found
            })
            .collect(),
    }
}

/// Sings one song, then leaves after its results.
pub fn run(song_path: &Path, options: &SingOptions) -> Result<()> {
    crate::game::run(crate::game::Start::OneSong(
        song_path.to_path_buf(),
        options.clone(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: u32, name: &str) -> MicInfo {
        MicInfo {
            id,
            name: name.to_owned(),
        }
    }

    #[test]
    fn options_are_read_in_any_order() {
        assert_eq!(parse_options(&[]), Ok(SingOptions::default()));
        let both = parse_options(&["--difficulty", "hard", "--mics", "2,3"]).expect("reads");
        assert_eq!(both.mics, MicChoice::Numbers(vec![2, 3]));
        assert_eq!(both.difficulties, [Difficulty::Hard; 4]);
        let list = parse_options(&["--difficulty", "easy,hard"]).expect("reads");
        assert_eq!(
            list.difficulties,
            [
                Difficulty::Easy,
                Difficulty::Hard,
                Difficulty::Medium,
                Difficulty::Medium
            ]
        );
        assert!(parse_options(&["--difficulty", "extreme"]).is_err());
        assert!(parse_options(&["--mics"]).is_err());
        assert!(parse_options(&["--loud", "yes"]).is_err());
    }

    #[test]
    fn mic_numbers_are_read() {
        assert_eq!(
            MicChoice::parse("2,3"),
            Some(MicChoice::Numbers(vec![2, 3]))
        );
        assert_eq!(MicChoice::parse(" 1 "), Some(MicChoice::Numbers(vec![1])));
        assert_eq!(MicChoice::parse("0"), None);
        assert_eq!(MicChoice::parse("a"), None);
        assert_eq!(MicChoice::parse(""), None);
    }

    #[test]
    fn all_leaves_out_controllers_numbers_pick_in_order() {
        let found = [
            info(10, "Built-in Audio Analog Stereo"),
            info(11, "DualSense Wireless Controller Mono"),
            info(12, "Logitech USB Microphone Mono"),
        ];
        let ids = |list: Vec<MicInfo>| list.iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids(chosen(&found, &MicChoice::All)), [10, 12]);
        // Asked for by number, even a controller's mic is used.
        let numbers = MicChoice::Numbers(vec![3, 2, 9]);
        assert_eq!(ids(chosen(&found, &numbers)), [12, 11]);
    }
}
