//! Movement shared by every screen, so it all feels of a piece: things come
//! in sliding and fading with the same ease, and focus rings glide from one
//! place to the next instead of jumping. Times and distances come from the
//! theme (`widgets.motion_*`).

use std::cell::RefCell;
use std::time::Instant;

use super::Rect;
use crate::gpu::draw::DrawList;
use crate::theme::Theme;

/// Fast at first, settling gently: 0 to 1 for `t` 0 to 1.
pub fn ease_out(t: f32) -> f32 {
    let left = 1.0 - t.clamp(0.0, 1.0);
    1.0 - left * left * left
}

/// Something coming in: when it started, on a timer of its own (menus
/// aren't timed by a song).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Appear {
    /// `None`: already there.
    since: Option<Instant>,
}

impl Appear {
    /// Just starting to come in.
    pub fn starting() -> Appear {
        Appear {
            since: Some(Instant::now()),
        }
    }

    /// Starting to come in after `delay_s`: one of several, in turn.
    pub fn after(delay_s: f32) -> Appear {
        let delay = std::time::Duration::from_secs_f32(delay_s.max(0.0));
        Appear {
            since: Some(Instant::now() + delay),
        }
    }

    pub fn restart(&mut self) {
        *self = Appear::starting();
    }

    /// How far in, eased, 0 to 1, when it takes `seconds` in all.
    pub fn amount(&self, seconds: f32) -> f32 {
        self.since.map_or(1.0, |since| {
            let elapsed = Instant::now().saturating_duration_since(since);
            amount_after(elapsed.as_secs_f32(), seconds)
        })
    }
}

/// How far in something is, eased, `elapsed` into `seconds`. Pure.
pub fn amount_after(elapsed: f32, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        1.0
    } else {
        ease_out(elapsed / seconds)
    }
}

/// Moves what was drawn since `mark` in from `from` (design units away,
/// at `amount` 0) and fades it in with `amount`.
pub fn arrive(list: &mut DrawList, mark: usize, amount: f32, (dx, dy): (f32, f32)) {
    if amount >= 1.0 {
        return;
    }
    GLIDES.with_borrow_mut(|g| g.moving = true);
    let away = 1.0 - amount;
    list.shift_since(mark, (dx * away, dy * away), amount);
}

/// A panel, dialog or menu drawn since `mark` comes in as the theme says:
/// up from below, fading in.
pub fn come_in(list: &mut DrawList, mark: usize, appear: &Appear, theme: &Theme) {
    let w = &theme.widgets;
    arrive(
        list,
        mark,
        appear.amount(w.motion_in),
        (0.0, w.motion_distance),
    );
}

/// Focus rings drawn this frame and last, by the order they are drawn.
struct Glides {
    /// Where each ring was shown last frame.
    shown: Vec<Rect>,
    /// Rings drawn so far this frame.
    drawn: usize,
    dt: f32,
    /// Jump straight there this frame (a new screen).
    snap: bool,
    moving: bool,
}

thread_local! {
    static GLIDES: RefCell<Glides> = const {
        RefCell::new(Glides {
            shown: Vec::new(),
            drawn: 0,
            dt: 0.0,
            snap: true,
            moving: false,
        })
    };
}

/// Starts a frame for the rings. `snap`: they jump to where they are drawn
/// (the screen just changed).
pub fn begin_frame(dt: f64, snap: bool) {
    GLIDES.with_borrow_mut(|g| {
        g.shown.truncate(g.drawn);
        g.drawn = 0;
        g.dt = dt.min(0.1) as f32;
        g.snap = snap;
        g.moving = false;
    });
}

/// A ring was still on its way, or something was coming in, last frame:
/// draw another soon.
pub fn is_gliding() -> bool {
    GLIDES.with_borrow(|g| g.moving)
}

/// Where to draw the next ring, which belongs at `target`: on its way
/// there from where it was, getting most of the way in `seconds`.
pub fn glide(target: Rect, seconds: f32) -> Rect {
    GLIDES.with_borrow_mut(|g| {
        let index = g.drawn;
        g.drawn += 1;
        let shown = match g.shown.get(index) {
            Some(&from) if !g.snap && seconds > 0.0 => {
                let k = 1.0 - (-g.dt / seconds * 3.0).exp();
                let step = |a: f32, b: f32| a + (b - a) * k;
                let next = Rect::new(
                    step(from.x, target.x),
                    step(from.y, target.y),
                    step(from.w, target.w),
                    step(from.h, target.h),
                );
                let close = (next.x - target.x).abs()
                    + (next.y - target.y).abs()
                    + (next.w - target.w).abs()
                    + (next.h - target.h).abs()
                    < 0.5;
                if close { target } else { next }
            }
            _ => target,
        };
        g.moving |= shown != target;
        if index < g.shown.len() {
            g.shown[index] = shown;
        } else {
            g.shown.push(shown);
        }
        shown
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_starts_fast_and_settles() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert!(ease_out(0.5) > 0.8);
        assert_eq!(ease_out(2.0), 1.0);
    }

    #[test]
    fn appearing_takes_its_time() {
        assert_eq!(amount_after(0.0, 0.2), 0.0);
        let half = amount_after(0.1, 0.2);
        assert!(half > 0.5 && half < 1.0);
        assert_eq!(amount_after(0.3, 0.2), 1.0);
        assert_eq!(Appear::default().amount(0.2), 1.0);
        assert!(Appear::starting().amount(10.0) < 0.1);
        assert_eq!(Appear::after(5.0).amount(0.2), 0.0);
    }

    #[test]
    fn rings_glide_to_where_they_belong() {
        let here = Rect::new(0.0, 0.0, 10.0, 10.0);
        let there = Rect::new(100.0, 0.0, 10.0, 10.0);
        begin_frame(1.0 / 60.0, true);
        assert_eq!(glide(here, 0.1), here);
        begin_frame(1.0 / 60.0, false);
        let first = glide(there, 0.1);
        assert!(first.x > 0.0 && first.x < 100.0, "{first:?}");
        for _ in 0..60 {
            begin_frame(1.0 / 60.0, false);
            glide(there, 0.1);
        }
        begin_frame(1.0 / 60.0, false);
        assert_eq!(glide(there, 0.1), there);
        assert!(!is_gliding());
        // A new screen: straight there.
        begin_frame(1.0 / 60.0, true);
        assert_eq!(glide(here, 0.1), here);
    }
}
