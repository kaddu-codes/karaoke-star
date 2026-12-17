//! Scrolling a long list by pointing at its top or bottom edge with a Wii
//! Remote (SPEC section 11, Pointing). Pure: the screen says where its
//! list is, and this says when to step it a row.

use super::Rect;

/// Held in a band this long before the first step: passing through it on
/// the way to something doesn't scroll.
const DELAY_S: f64 = 0.35;
/// Time between steps at the band's inner side and at the list's very
/// edge: deeper in the band is faster.
const SLOWEST_S: f64 = 0.4;
const FASTEST_S: f64 = 0.07;

/// A pointer that leaves the bands for less than this still scrolls: a
/// remote held near the edge trembles in and out of it.
const GRACE_S: f64 = 0.25;

/// Where `at` is in `area`'s edge bands, `band` deep: -1 for the top, 1
/// for the bottom, with how deep in, from 0 at the band's inner side to 1
/// at the edge. `None` outside them, or outside the area; `past` counts as
/// much as `band` beyond the edge too, at full depth, for a pointer
/// already scrolling.
pub fn edge(area: Rect, at: (f32, f32), band: f32, past: bool) -> Option<(i32, f32)> {
    let band = band.min(area.h / 3.0);
    let beyond = if past { band } else { 0.0 };
    let beside = at.0 < area.x || at.0 > area.x + area.w;
    if beside || band <= 0.0 {
        return None;
    }
    let from_top = at.1 - area.y;
    let from_bottom = area.y + area.h - at.1;
    if from_top < -beyond || from_bottom < -beyond {
        None
    } else if from_top < band {
        Some((-1, (1.0 - from_top / band).min(1.0)))
    } else if from_bottom < band {
        Some((1, (1.0 - from_bottom / band).min(1.0)))
    } else {
        None
    }
}

/// One pointer's scrolling, frame to frame.
#[derive(Debug, Clone, Default)]
pub struct EdgeScroll {
    /// The direction held, and when the next step is due.
    held: Option<(i32, f64)>,
    /// When the pointer was last in a band.
    seen: f64,
}

impl EdgeScroll {
    /// The pointer at `at` in the list `area` with bands `band` deep, at
    /// time `now` in seconds: the step to take this frame, if any.
    pub fn tick(&mut self, area: Rect, at: (f32, f32), band: f32, now: f64) -> Option<i32> {
        let Some((direction, depth)) = edge(area, at, band, self.held.is_some()) else {
            if now - self.seen > GRACE_S {
                self.held = None;
            }
            return None;
        };
        self.seen = now;
        match self.held {
            Some((held, due)) if held == direction => {
                if now < due {
                    return None;
                }
                let depth = f64::from(depth.clamp(0.0, 1.0));
                let wait = SLOWEST_S + (FASTEST_S - SLOWEST_S) * depth;
                self.held = Some((direction, now + wait));
                Some(direction)
            }
            _ => {
                self.held = Some((direction, now + DELAY_S));
                None
            }
        }
    }

    /// No list to scroll, or no pointer.
    pub fn stop(&mut self) {
        self.held = None;
    }

    /// Whether the pointer is scrolling, or about to: it highlights
    /// nothing meanwhile.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 100.0,
        y: 100.0,
        w: 800.0,
        h: 500.0,
    };

    #[test]
    fn the_bands_are_at_the_top_and_bottom_only() {
        assert_eq!(edge(AREA, (500.0, 100.0), 60.0, false), Some((-1, 1.0)));
        assert_eq!(edge(AREA, (500.0, 130.0), 60.0, false), Some((-1, 0.5)));
        assert_eq!(edge(AREA, (500.0, 570.0), 60.0, false), Some((1, 0.5)));
        assert_eq!(edge(AREA, (500.0, 350.0), 60.0, false), None);
        // Beside the list, or above it: no; above it once scrolling, yes.
        assert_eq!(edge(AREA, (50.0, 110.0), 60.0, false), None);
        assert_eq!(edge(AREA, (500.0, 90.0), 60.0, false), None);
        assert_eq!(edge(AREA, (500.0, 90.0), 60.0, true), Some((-1, 1.0)));
        assert_eq!(edge(AREA, (500.0, 30.0), 60.0, true), None);
    }

    #[test]
    fn it_waits_then_steps_faster_deeper_in() {
        let mut s = EdgeScroll::default();
        let tick = |s: &mut EdgeScroll, y: f32, now: f64| s.tick(AREA, (500.0, y), 60.0, now);
        let deep = 599.0;
        assert_eq!(tick(&mut s, deep, 0.0), None);
        assert_eq!(tick(&mut s, deep, 0.2), None, "just passing through");
        assert_eq!(tick(&mut s, deep, 0.36), Some(1));
        assert_eq!(tick(&mut s, deep, 0.40), None);
        assert_eq!(tick(&mut s, deep, 0.44), Some(1));
        // At the band's inner side, slower.
        let shallow = 541.0;
        assert_eq!(tick(&mut s, shallow, 0.52), Some(1));
        assert_eq!(tick(&mut s, shallow, 0.8), None);
        assert_eq!(tick(&mut s, shallow, 0.93), Some(1));
        // Leaving the band stops it; coming back waits again.
        assert_eq!(tick(&mut s, 350.0, 1.0), None);
        assert_eq!(tick(&mut s, 350.0, 1.3), None);
        assert!(!s.is_held());
        assert_eq!(tick(&mut s, 101.0, 1.4), None);
        assert_eq!(tick(&mut s, 101.0, 1.5), None);
    }

    #[test]
    fn trembling_past_the_edge_keeps_it_going() {
        let mut s = EdgeScroll::default();
        let tick = |s: &mut EdgeScroll, y: f32, now: f64| s.tick(AREA, (500.0, y), 60.0, now);
        assert_eq!(tick(&mut s, 590.0, 0.0), None);
        // Just past the list's bottom, and briefly far out: still held.
        assert_eq!(tick(&mut s, 620.0, 0.2), None);
        assert_eq!(tick(&mut s, 700.0, 0.3), None);
        assert_eq!(tick(&mut s, 620.0, 0.4), Some(1));
        // Not started out there, though: a button below the list.
        let mut fresh = EdgeScroll::default();
        assert_eq!(tick(&mut fresh, 620.0, 0.0), None);
        assert!(!fresh.is_held());
    }
}
