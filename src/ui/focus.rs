//! Moving focus with the D-pad: to the nearest element in that direction
//! (SPEC section 11). Pure.

use super::Rect;
use crate::input::repeat::Direction;

/// An element must be at least this far ahead to count, so one beside the
/// current one isn't picked for "down".
const AHEAD_AT_LEAST: f32 = 6.0;
/// Being off to the side costs this much more than being far ahead, so
/// focus prefers to go straight.
const SIDEWAYS_COST: f32 = 2.5;

/// The element focus moves to from `rects[from]`, if any. Distances are
/// between centres, with the designs' own costs. A candidate's centre must
/// also lie past the current element's edge: a tall row isn't "above" a
/// navigation item that is only a little higher.
pub fn nearest(rects: &[Rect], from: usize, direction: Direction) -> Option<usize> {
    let here = rects.get(from)?;
    let (hx, hy) = here.centre();
    let mut best: Option<(usize, f32)> = None;
    for (i, rect) in rects.iter().enumerate() {
        if i == from {
            continue;
        }
        let (x, y) = rect.centre();
        let (dx, dy) = (x - hx, y - hy);
        let (ahead, sideways, half) = match direction {
            Direction::Left => (-dx, dy, here.w / 2.0),
            Direction::Right => (dx, dy, here.w / 2.0),
            Direction::Up => (-dy, dx, here.h / 2.0),
            Direction::Down => (dy, dx, here.h / 2.0),
        };
        if ahead < AHEAD_AT_LEAST.max(half) {
            continue;
        }
        let cost = ahead + sideways.abs() * SIDEWAYS_COST;
        if best.is_none_or(|(_, c)| cost < c) {
            best = Some((i, cost));
        }
    }
    best.map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32) -> Rect {
        Rect::new(x, y, 100.0, 40.0)
    }

    #[test]
    fn moves_through_a_column_and_stops_at_the_end() {
        let column = [rect(0.0, 0.0), rect(0.0, 50.0), rect(0.0, 100.0)];
        assert_eq!(nearest(&column, 0, Direction::Down), Some(1));
        assert_eq!(nearest(&column, 1, Direction::Down), Some(2));
        assert_eq!(nearest(&column, 2, Direction::Down), None);
        assert_eq!(nearest(&column, 2, Direction::Up), Some(1));
        assert_eq!(nearest(&column, 1, Direction::Left), None);
    }

    #[test]
    fn prefers_straight_ahead_to_closer_but_sideways() {
        // From the nav on the left, Right goes to the row level with it,
        // not to the row above that is a little nearer.
        let rects = [
            Rect::new(18.0, 130.0, 194.0, 48.0),
            Rect::new(500.0, 80.0, 330.0, 44.0),
            Rect::new(560.0, 140.0, 330.0, 44.0),
        ];
        assert_eq!(nearest(&rects, 0, Direction::Right), Some(2));
    }

    #[test]
    fn something_level_is_not_below() {
        // Side by side, a hair lower: not a candidate for Down.
        let rects = [rect(0.0, 0.0), rect(120.0, 3.0)];
        assert_eq!(nearest(&rects, 0, Direction::Down), None);
        assert_eq!(nearest(&rects, 0, Direction::Right), Some(1));
    }

    #[test]
    fn a_tall_row_is_not_below_a_slightly_higher_item() {
        // A settings row beside the navigation: Up from it goes to the
        // button above, not into the navigation.
        let rects = [
            Rect::new(262.0, 76.0, 720.0, 76.0),
            Rect::new(18.0, 76.0, 194.0, 48.0),
            Rect::new(1110.0, 24.0, 138.0, 44.0),
        ];
        assert_eq!(nearest(&rects, 0, Direction::Up), Some(2));
        assert_eq!(nearest(&rects, 0, Direction::Left), Some(1));
    }

    #[test]
    fn nothing_to_move_from() {
        assert_eq!(nearest(&[], 0, Direction::Down), None);
    }
}
