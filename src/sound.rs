//! Sound effects: which sound goes with what (SPEC section 8, "Sound
//! effects"). Pure: the sounds themselves, and a queue that screens add
//! to; `audio::effects` plays them.
//!
//! The files in `assets/sounds/` are 48 kHz mono 16-bit samples, trimmed
//! and levelled from CC0 sounds (`assets/sounds/README.md`). They are built
//! into the program, so nothing is read from disk.
//!
//! **Who asks for a sound.** Screens call `cue` for their own moments
//! (pause, a star on the results). Ordinary presses get theirs from
//! `for_presses`, which the game uses when the screen asked for nothing
//! that frame. Python comparison: the queue is like a module-level list
//! that screens append to and the game empties once a frame.

use std::cell::RefCell;

use crate::input::{Action, Press};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cue {
    /// Focus moved, a slider stepped, a key typed.
    Move,
    Confirm,
    Back,
    /// Not allowed: a name that is taken, a test that could not run.
    Cant,
    /// The song stops for the pause menu: a record scratch.
    Pause,
    /// The same scratch backwards: the song comes back.
    Resume,
    /// Each number of the count before the song goes on.
    Countdown,
    /// A star filled on the results.
    Star,
    /// A new personal best or song record.
    Best,
    /// The crown lands.
    Applause,
}

pub const ALL: [Cue; 10] = [
    Cue::Move,
    Cue::Confirm,
    Cue::Back,
    Cue::Cant,
    Cue::Pause,
    Cue::Resume,
    Cue::Countdown,
    Cue::Star,
    Cue::Best,
    Cue::Applause,
];

impl Cue {
    pub fn index(self) -> usize {
        ALL.iter().position(|c| *c == self).unwrap_or(0)
    }
}

fn bytes(cue: Cue) -> &'static [u8] {
    match cue {
        Cue::Move => include_bytes!("../assets/sounds/move.s16"),
        Cue::Confirm => include_bytes!("../assets/sounds/confirm.s16"),
        Cue::Back => include_bytes!("../assets/sounds/back.s16"),
        Cue::Cant => include_bytes!("../assets/sounds/cant.s16"),
        Cue::Pause | Cue::Resume => include_bytes!("../assets/sounds/scratch.s16"),
        Cue::Countdown => include_bytes!("../assets/sounds/countdown.s16"),
        Cue::Star => include_bytes!("../assets/sounds/star.s16"),
        Cue::Best => include_bytes!("../assets/sounds/best.s16"),
        Cue::Applause => include_bytes!("../assets/sounds/applause.s16"),
    }
}

/// A sound's samples, -1 to 1, mono at 48 kHz.
pub fn samples(cue: Cue) -> Vec<f32> {
    let mut out: Vec<f32> = bytes(cue)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
        .collect();
    if cue == Cue::Resume {
        out.reverse();
    }
    out
}

thread_local! {
    static QUEUE: RefCell<Vec<Cue>> = const { RefCell::new(Vec::new()) };
}

/// Asks for a sound this frame. Main thread only, like the screens.
pub fn cue(cue: Cue) {
    QUEUE.with(|q| q.borrow_mut().push(cue));
}

/// The sounds asked for since the last call.
pub fn take() -> Vec<Cue> {
    QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// The sound for ordinary presses: the last one that has a sound.
pub fn for_presses(presses: &[Press]) -> Option<Cue> {
    presses.iter().rev().find_map(|p| match p.action {
        Action::Confirm | Action::Search | Action::Random | Action::Pause => Some(Cue::Confirm),
        Action::Back | Action::Erase => Some(Cue::Back),
        Action::Up
        | Action::Down
        | Action::Left
        | Action::Right
        | Action::PreviousTab
        | Action::NextTab
        | Action::PreviousLetter
        | Action::NextLetter => Some(Cue::Move),
        Action::Background => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_there_short_and_not_too_loud() {
        for cue in ALL {
            let s = samples(cue);
            let seconds = s.len() as f32 / 48_000.0;
            assert!(seconds > 0.03 && seconds < 4.0, "{cue:?}: {seconds} s");
            let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.05 && peak < 0.9, "{cue:?}: peak {peak}");
            assert_eq!(
                cue.index(),
                ALL.iter().position(|c| *c == cue).unwrap_or(99)
            );
        }
    }

    #[test]
    fn resuming_is_the_pause_scratch_backwards() {
        let mut back = samples(Cue::Resume);
        back.reverse();
        assert_eq!(back, samples(Cue::Pause));
    }

    #[test]
    fn presses_and_the_queue() {
        let press = |action| Press {
            action,
            repeat: false,
        };
        assert_eq!(for_presses(&[]), None);
        assert_eq!(for_presses(&[press(Action::Down)]), Some(Cue::Move));
        assert_eq!(
            for_presses(&[press(Action::Down), press(Action::Back)]),
            Some(Cue::Back)
        );
        assert_eq!(for_presses(&[press(Action::Background)]), None);
        cue(Cue::Star);
        cue(Cue::Applause);
        assert_eq!(take(), [Cue::Star, Cue::Applause]);
        assert!(take().is_empty());
    }
}
