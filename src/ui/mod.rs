//! Shared widgets: button, segmented control, slider, switch, side
//! navigation, settings rows and the hint bar. SPEC sections 3 and 11,
//! design `08`.
//!
//! Widgets are drawing functions plus small pure helpers for their values
//! (`step`). A screen keeps its own state and focus, lays its widgets out
//! as `Rect`s, and uses the same rects for drawing and for `focus::nearest`.
//! Every colour and size comes from the theme (rule 7).

pub mod focus;
pub mod hints;
pub mod key_caps;
pub mod motion;
pub mod name_dialog;
pub mod neon;
pub mod records;
pub mod text_cache;
pub mod widgets;

/// A rectangle in design units.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Larger by `by` on every side.
    pub fn grown(&self, by: f32) -> Rect {
        Rect::new(
            self.x - by,
            self.y - by,
            self.w + 2.0 * by,
            self.h + 2.0 * by,
        )
    }
}

/// A value moved one `step` towards `direction` (-1 or +1) within
/// `min..=max`. `None` at the end: the control can't take the move, so focus
/// may leave instead.
pub fn step(value: i32, direction: i32, step: i32, min: i32, max: i32) -> Option<i32> {
    let next = (value + direction * step).clamp(min, max);
    (next != value).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_stop_at_the_ends() {
        assert_eq!(step(1, 1, 1, 0, 2), Some(2));
        assert_eq!(step(2, 1, 1, 0, 2), None);
        assert_eq!(step(0, -1, 1, 0, 2), None);
        assert_eq!(step(295, 1, 10, 0, 300), Some(300));
        assert_eq!(step(120, -1, 5, 0, 300), Some(115));
    }
}
