//! Pointing at the menus with a Wii Remote or the mouse (SPEC section 11,
//! Pointing). Positions are fractions of the window, from its top left;
//! screens turn them into their own units. Pointing highlights what is
//! under the pointer; a click, or A on a remote that points at the window,
//! acts on it.

use super::aim::Calibration;
use super::wiimote::{RemoteView, Remotes};

/// A pointer on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    /// A Wii Remote's player slot, for its colour; `None` for the mouse.
    pub slot: Option<usize>,
    pub at: (f32, f32),
}

/// What pointing did since the last frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PointerFrame {
    /// The pointers to draw.
    pub shown: Vec<Pointer>,
    /// Where pointers moved to, or appeared: what is there is highlighted.
    pub moved: Vec<Pointer>,
    /// Where the mouse was clicked, or a remote's A pressed.
    pub clicks: Vec<(f32, f32)>,
}

/// Moves smaller than this, as a fraction of the window, don't count: a
/// remote held still trembles a little.
const MOVE_AT_LEAST: f32 = 0.004;

pub struct Pointing {
    remotes: Remotes,
    /// The mouse cursor while it is shown.
    mouse: Option<(f32, f32)>,
    clicks: Vec<(f32, f32)>,
    /// The window's size, in the units of SDL's mouse events.
    window: (f32, f32),
    shown: Vec<Pointer>,
    /// A stand-in remote's pointer, for `devshot`.
    pub fake_remote: Option<(f32, f32)>,
    /// The remotes' setup, from the settings.
    pub calibration: Calibration,
}

impl Default for Pointing {
    fn default() -> Pointing {
        Pointing::new()
    }
}

impl Pointing {
    pub fn new() -> Pointing {
        Pointing {
            remotes: Remotes::new(),
            mouse: None,
            clicks: Vec::new(),
            window: (1.0, 1.0),
            shown: Vec::new(),
            fake_remote: None,
            calibration: Calibration::default(),
        }
    }

    /// The window's size in SDL's window coordinates (not pixels), which
    /// mouse events use. Call each frame.
    pub fn set_window(&mut self, width: f32, height: f32) {
        self.window = (width.max(1.0), height.max(1.0));
    }

    fn fraction(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x / self.window.0).clamp(0.0, 1.0),
            (y / self.window.1).clamp(0.0, 1.0),
        )
    }

    pub fn mouse_moved(&mut self, x: f32, y: f32) {
        self.mouse = Some(self.fraction(x, y));
    }

    pub fn mouse_clicked(&mut self, x: f32, y: f32) {
        let at = self.fraction(x, y);
        self.mouse = Some(at);
        self.clicks.push(at);
    }

    /// A on the remote whose buttons are SDL's `device`: a click where it
    /// points. False if it doesn't point at the window: A confirms then.
    pub fn remote_clicked(&mut self, device: &str) -> bool {
        match self.remotes.pointer_of(device, &self.calibration) {
            Some(at) => {
                self.clicks.push(at);
                true
            }
            None => false,
        }
    }

    /// What each remote sees and aims at, for the setup screen.
    pub fn remote_views(&self) -> Vec<RemoteView> {
        self.remotes.views()
    }

    /// A key, or a button on a controller that doesn't point: the mouse
    /// cursor goes until the mouse moves again.
    pub fn hide_mouse(&mut self) {
        self.mouse = None;
    }

    /// At the start, and when a controller connects: it may be a Wii
    /// Remote.
    pub fn look_for_remotes(&self) {
        self.remotes.look();
    }

    /// Remotes send readings all the time: wait for events only briefly.
    pub fn is_active(&self) -> bool {
        self.remotes.any()
    }

    /// Once a frame: the remotes' readings taken in, what to draw, and
    /// what moved.
    pub fn frame(&mut self) -> PointerFrame {
        self.remotes.update();
        let mut shown: Vec<Pointer> = self
            .remotes
            .pointers(&self.calibration)
            .into_iter()
            .map(|(slot, at)| Pointer {
                slot: Some(slot),
                at,
            })
            .collect();
        if let Some(at) = self.fake_remote {
            shown.push(Pointer { slot: Some(0), at });
        }
        if let Some(at) = self.mouse {
            shown.push(Pointer { slot: None, at });
        }
        let moved = moves(&self.shown, &shown);
        self.shown = shown.clone();
        PointerFrame {
            shown,
            moved,
            clicks: std::mem::take(&mut self.clicks),
        }
    }
}

/// Where pointers moved to since `before`, or appeared. Pure.
fn moves(before: &[Pointer], now: &[Pointer]) -> Vec<Pointer> {
    now.iter()
        .filter(|p| {
            before.iter().find(|b| b.slot == p.slot).is_none_or(|b| {
                (b.at.0 - p.at.0).abs() >= MOVE_AT_LEAST || (b.at.1 - p.at.1).abs() >= MOVE_AT_LEAST
            })
        })
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(slot: Option<usize>, x: f32, y: f32) -> Pointer {
        Pointer { slot, at: (x, y) }
    }

    #[test]
    fn only_real_moves_and_new_pointers_count() {
        let before = [at(Some(0), 0.5, 0.5), at(None, 0.1, 0.1)];
        let now = [
            at(Some(0), 0.501, 0.5),
            at(None, 0.2, 0.1),
            at(Some(1), 0.7, 0.7),
        ];
        assert_eq!(moves(&before, &now), vec![now[1], now[2]]);
    }

    #[test]
    fn the_mouse_shows_when_moved_and_hides_on_a_button() {
        let mut pointing = Pointing::new();
        pointing.set_window(1000.0, 500.0);
        pointing.mouse_moved(250.0, 250.0);
        let frame = pointing.frame();
        assert_eq!(frame.shown, vec![at(None, 0.25, 0.5)]);
        assert_eq!(frame.moved, vec![at(None, 0.25, 0.5)]);
        // Resting: shown, not moved.
        assert!(pointing.frame().moved.is_empty());
        pointing.hide_mouse();
        assert!(pointing.frame().shown.is_empty());
        pointing.mouse_clicked(500.0, 0.0);
        assert_eq!(pointing.frame().clicks, vec![(0.5, 0.0)]);
    }
}
