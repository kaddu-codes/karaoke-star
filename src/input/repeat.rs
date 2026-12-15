//! Timing for held buttons, the left stick, and Steam's echoes. Pure: times
//! are seconds from any fixed start, so the tests need no SDL.

use super::Action;

/// A held move repeats after this long...
pub const REPEAT_AFTER_S: f64 = 0.35;
/// ...then this often.
pub const REPEAT_EVERY_S: f64 = 0.09;

/// The left stick counts as pressed past this far, and as released again
/// below `STICK_RELEASE`. The gap stops a stick resting near the line from
/// pressing over and over.
pub const STICK_PRESS: f32 = 0.5;
pub const STICK_RELEASE: f32 = 0.35;

/// A press of the same button on another controller within this long is
/// an echo: Steam can show one controller twice.
pub const ECHO_WITHIN_S: f64 = 0.04;

/// Repeats the move that was pressed last, while it is held. `K` says what
/// is held (a key, a D-pad button, a stick), so releasing something else
/// doesn't stop it.
#[derive(Debug)]
pub struct Repeat<K> {
    held: Option<(K, Action)>,
    next_s: f64,
}

// Written out: deriving would ask for `K: Default`, which isn't needed.
impl<K> Default for Repeat<K> {
    fn default() -> Self {
        Repeat {
            held: None,
            next_s: 0.0,
        }
    }
}

impl<K: PartialEq + Copy> Repeat<K> {
    pub fn press(&mut self, key: K, action: Action, now_s: f64) {
        self.held = Some((key, action));
        self.next_s = now_s + REPEAT_AFTER_S;
    }

    pub fn release(&mut self, key: K) {
        if self.held.is_some_and(|(k, _)| k == key) {
            self.held = None;
        }
    }

    /// Forget whatever is held, such as when its controller goes away.
    pub fn stop(&mut self) {
        self.held = None;
    }

    pub fn is_holding(&self) -> bool {
        self.held.is_some()
    }

    /// The repeat due by `now_s`, if any. At most one per call: after a
    /// long frame the focus moves one step, not five.
    pub fn due(&mut self, now_s: f64) -> Option<Action> {
        let (_, action) = self.held?;
        if now_s < self.next_s {
            return None;
        }
        // On time: keep the steady beat. Far behind: start it again from now.
        self.next_s = if now_s - self.next_s > REPEAT_EVERY_S {
            now_s + REPEAT_EVERY_S
        } else {
            self.next_s + REPEAT_EVERY_S
        };
        Some(action)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub fn action(self) -> Action {
        match self {
            Direction::Up => Action::Up,
            Direction::Down => Action::Down,
            Direction::Left => Action::Left,
            Direction::Right => Action::Right,
        }
    }
}

/// Where the stick points, from its position (-1 to 1, y down) and where
/// it pointed before. The longer axis wins; the old direction holds until
/// the stick comes back below `STICK_RELEASE`.
pub fn stick_direction(x: f32, y: f32, before: Option<Direction>) -> Option<Direction> {
    let along = |d: Direction| match d {
        Direction::Up => -y,
        Direction::Down => y,
        Direction::Left => -x,
        Direction::Right => x,
    };
    if let Some(d) = before
        && along(d) >= STICK_RELEASE
    {
        return Some(d);
    }
    let (dx, dy) = (x.abs(), y.abs());
    if dx.max(dy) < STICK_PRESS {
        return None;
    }
    Some(match (dx >= dy, x > 0.0, y > 0.0) {
        (true, true, _) => Direction::Right,
        (true, false, _) => Direction::Left,
        (false, _, true) => Direction::Down,
        (false, _, false) => Direction::Up,
    })
}

/// A trigger is a range, not a button: pressed past `STICK_PRESS`,
/// released below `STICK_RELEASE`.
pub fn trigger_down(value: f32, before: bool) -> bool {
    if before {
        value >= STICK_RELEASE
    } else {
        value >= STICK_PRESS
    }
}

/// Drops echoes: the same button from another controller just after.
#[derive(Debug, Default)]
pub struct Echoes {
    last: Option<(u32, Action, f64)>,
}

impl Echoes {
    /// True if this press from `controller` should count.
    pub fn is_new(&mut self, controller: u32, action: Action, now_s: f64) -> bool {
        if let Some((c, a, at)) = self.last
            && c != controller
            && a == action
            && now_s - at < ECHO_WITHIN_S
        {
            return false;
        }
        self.last = Some((controller, action, now_s));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_move_repeats_after_a_pause_then_steadily() {
        let mut r = Repeat::default();
        r.press('k', Action::Down, 0.0);
        assert_eq!(r.due(0.2), None);
        assert_eq!(r.due(0.35), Some(Action::Down));
        assert_eq!(r.due(0.40), None);
        assert_eq!(r.due(0.44), Some(Action::Down));
        assert_eq!(r.due(0.53), Some(Action::Down));
        // 2 s of a held key at 60 frames a second: about 19 repeats.
        let mut r = Repeat::default();
        r.press('k', Action::Down, 0.0);
        let count = (1..=120)
            .filter(|f| r.due(f64::from(*f) / 60.0).is_some())
            .count();
        assert!((18..=20).contains(&count), "{count}");
    }

    #[test]
    fn releasing_stops_only_what_is_held() {
        let mut r = Repeat::default();
        r.press('a', Action::Left, 0.0);
        r.press('b', Action::Right, 0.1);
        r.release('a');
        assert_eq!(r.due(1.0), Some(Action::Right));
        r.release('b');
        assert!(!r.is_holding());
        assert_eq!(r.due(2.0), None);
    }

    #[test]
    fn a_long_frame_gives_one_repeat_not_many() {
        let mut r = Repeat::default();
        r.press('k', Action::Up, 0.0);
        assert_eq!(r.due(3.0), Some(Action::Up));
        assert_eq!(r.due(3.01), None);
        assert_eq!(r.due(3.09), Some(Action::Up));
    }

    #[test]
    fn the_stick_points_along_its_longer_axis() {
        assert_eq!(stick_direction(0.2, 0.1, None), None);
        assert_eq!(stick_direction(0.9, 0.3, None), Some(Direction::Right));
        assert_eq!(stick_direction(-0.3, -0.8, None), Some(Direction::Up));
        assert_eq!(stick_direction(0.1, 0.6, None), Some(Direction::Down));
        assert_eq!(stick_direction(-0.7, 0.0, None), Some(Direction::Left));
    }

    #[test]
    fn the_stick_holds_until_it_comes_back() {
        let right = Some(Direction::Right);
        // Below the press line but above the release line: still right.
        assert_eq!(stick_direction(0.4, 0.0, right), right);
        // Drifting towards a diagonal doesn't switch while still held.
        assert_eq!(stick_direction(0.5, 0.6, right), right);
        assert_eq!(stick_direction(0.3, 0.0, right), None);
    }

    #[test]
    fn triggers_have_the_same_gap() {
        assert!(!trigger_down(0.4, false));
        assert!(trigger_down(0.6, false));
        assert!(trigger_down(0.4, true));
        assert!(!trigger_down(0.2, true));
    }

    #[test]
    fn a_press_echoed_by_another_controller_counts_once() {
        let mut e = Echoes::default();
        assert!(e.is_new(1, Action::Confirm, 10.0));
        assert!(!e.is_new(2, Action::Confirm, 10.01));
        // The same controller pressing twice quickly is two presses.
        assert!(e.is_new(1, Action::Confirm, 10.02));
        // Two players pressing different buttons together: both count.
        assert!(e.is_new(2, Action::Back, 10.03));
        // Later presses from another controller count.
        assert!(e.is_new(2, Action::Back, 10.2));
    }
}
