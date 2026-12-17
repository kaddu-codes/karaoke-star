//! Screenshots for developing: `KS_SHOT=out.ppm` saves one frame and
//! quits. `KS_KEYS` presses actions first, to reach a screen, as a comma
//! separated list: action names (`Confirm`, `Down`, ...), `wait:<seconds>`,
//! and the mouse: `point:<x>/<y>` moves it and `click:<x>/<y>` clicks, at
//! fractions of the window.
//! Each action comes a quarter of a second after the one before, and the
//! picture is taken a second after the last, so screens can settle.
//!
//! Example: `KS_KEYS=wait:2,Pause,NextTab KS_SHOT=/tmp/s.ppm cargo run`.
//! `KS_SIZE=1920x1080` opens the window at that size (see `app::open`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::input::{Action, Press};

const BETWEEN: Duration = Duration::from_millis(250);
const SETTLE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Press(Action),
    Wait(f64),
    /// The mouse at fractions of the window; `true` clicks there.
    Mouse(f32, f32, bool),
    /// A stand-in for a Wii Remote's pointer, held there from now on.
    Remote(f32, f32),
}

pub struct DevShot {
    path: PathBuf,
    steps: Vec<Step>,
    next: usize,
    due: Instant,
    mouse: Vec<(f32, f32, bool)>,
    remote: Option<(f32, f32)>,
}

impl DevShot {
    /// From the environment; `None` unless `KS_SHOT` is set.
    pub fn from_env() -> Option<DevShot> {
        let path = PathBuf::from(std::env::var_os("KS_SHOT")?);
        let keys = std::env::var("KS_KEYS").unwrap_or_default();
        let steps = match parse(&keys) {
            Ok(steps) => steps,
            Err(bad) => {
                tracing::warn!("KS_KEYS: unknown step {bad:?}, ignoring the keys");
                Vec::new()
            }
        };
        Some(DevShot {
            path,
            steps,
            next: 0,
            due: Instant::now() + SETTLE,
            mouse: Vec::new(),
            remote: None,
        })
    }

    /// The presses due now.
    pub fn presses(&mut self, now: Instant) -> Vec<Press> {
        let mut out = Vec::new();
        while now >= self.due && self.next < self.steps.len() {
            match self.steps[self.next] {
                Step::Press(action) => {
                    out.push(Press::new(action));
                    self.due = now + BETWEEN;
                }
                Step::Wait(s) => self.due = now + Duration::from_secs_f64(s.max(0.0)),
                Step::Mouse(x, y, click) => {
                    self.mouse.push((x, y, click));
                    self.due = now + BETWEEN;
                }
                Step::Remote(x, y) => {
                    self.remote = Some((x, y));
                    self.due = now + BETWEEN;
                }
            }
            self.next += 1;
            if self.next == self.steps.len() {
                self.due = self.due.max(now + SETTLE);
            }
        }
        out
    }

    /// The mouse's steps due, taken with the presses.
    pub fn take_mouse(&mut self) -> Vec<(f32, f32, bool)> {
        std::mem::take(&mut self.mouse)
    }

    /// Where the stand-in remote points, once a step put it there.
    pub fn remote(&self) -> Option<(f32, f32)> {
        self.remote
    }

    /// Time to take the picture: every step done and settled.
    pub fn ready(&self, now: Instant) -> bool {
        self.next >= self.steps.len() && now >= self.due
    }

    pub fn save(&self, width: u32, height: u32, rgb: &[u8]) -> Result<()> {
        write_ppm(&self.path, width, height, rgb)
    }
}

/// The steps of `KS_KEYS`, or the first one not understood.
pub fn parse(keys: &str) -> Result<Vec<Step>, String> {
    keys.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if let Some(seconds) = s.strip_prefix("wait:") {
                return seconds.parse().map(Step::Wait).map_err(|_| s.to_owned());
            }
            for prefix in ["point:", "click:", "remote:"] {
                if let Some(at) = s.strip_prefix(prefix) {
                    let (x, y) = at.split_once('/').ok_or_else(|| s.to_owned())?;
                    let x = x.parse().map_err(|_| s.to_owned())?;
                    let y = y.parse().map_err(|_| s.to_owned())?;
                    return Ok(match prefix {
                        "remote:" => Step::Remote(x, y),
                        _ => Step::Mouse(x, y, prefix == "click:"),
                    });
                }
            }
            action(s).map(Step::Press).ok_or_else(|| s.to_owned())
        })
        .collect()
}

fn action(name: &str) -> Option<Action> {
    Some(match name {
        "Confirm" => Action::Confirm,
        "Back" => Action::Back,
        "Search" => Action::Search,
        "Random" => Action::Random,
        "PreviousTab" => Action::PreviousTab,
        "NextTab" => Action::NextTab,
        "PreviousLetter" => Action::PreviousLetter,
        "NextLetter" => Action::NextLetter,
        "Pause" => Action::Pause,
        "Up" => Action::Up,
        "Down" => Action::Down,
        "Left" => Action::Left,
        "Right" => Action::Right,
        "Background" => Action::Background,
        "Erase" => Action::Erase,
        _ => return None,
    })
}

fn write_ppm(path: &Path, width: u32, height: u32, rgb: &[u8]) -> Result<()> {
    let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
    bytes.extend_from_slice(rgb);
    std::fs::write(path, bytes).with_context(|| format!("could not write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_actions_and_waits() {
        assert_eq!(
            parse("wait:2, Down,Confirm,"),
            Ok(vec![
                Step::Wait(2.0),
                Step::Press(Action::Down),
                Step::Press(Action::Confirm)
            ])
        );
        assert_eq!(parse(""), Ok(vec![]));
        assert_eq!(parse("Down,Jump"), Err("Jump".to_owned()));
        assert_eq!(
            parse("point:0.5/0.25,click:1/0"),
            Ok(vec![
                Step::Mouse(0.5, 0.25, false),
                Step::Mouse(1.0, 0.0, true)
            ])
        );
    }

    #[test]
    fn presses_come_one_at_a_time_then_the_picture() {
        let start = Instant::now();
        let mut shot = DevShot {
            path: PathBuf::new(),
            steps: vec![Step::Press(Action::Down), Step::Press(Action::Up)],
            next: 0,
            due: start,
            mouse: Vec::new(),
            remote: None,
        };
        assert_eq!(shot.presses(start).len(), 1);
        assert!(shot.presses(start).is_empty());
        let later = start + BETWEEN;
        assert_eq!(shot.presses(later).len(), 1);
        assert!(!shot.ready(later));
        assert!(shot.ready(later + SETTLE));
    }
}
