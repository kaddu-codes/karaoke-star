//! Vinyl records (the Jukebox theme's `[records]`): one drawing function
//! for every screen, and the small pure helpers that move them. Only the
//! label turns; the light on the disc stands still, as on a real record.
//!
//! Records turn on frame time: they are decoration, not song time (rule 1
//! is about notes, lyrics, video and scoring).

use crate::gpu::draw::{DrawList, Record, RecordLabel, RecordLook};
use crate::theme::{Records, Rgba};

/// How a record turns: its label's angle, and how fast it goes as a part
/// of full speed, coming up to speed and slowing to a stop gently.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Spin {
    pub angle: f32,
    speed: f32,
}

impl Spin {
    /// `dt` seconds on, turning if `wanted` (and the sparkles aren't off).
    pub fn update(&mut self, dt: f32, wanted: bool, look: &Records) {
        let dt = dt.clamp(0.0, 0.1);
        let step = if look.spin_change_s > 0.0 {
            dt / look.spin_change_s
        } else {
            1.0
        };
        self.speed = if wanted {
            (self.speed + step).min(1.0)
        } else {
            (self.speed - step).max(0.0)
        };
        if look.turn_s > 0.0 {
            self.angle += self.speed * std::f32::consts::TAU * dt / look.turn_s;
            self.angle %= std::f32::consts::TAU;
        }
    }

    /// Still turning, if only slowing down: the screen must keep drawing.
    pub fn is_turning(&self) -> bool {
        self.speed > 0.0
    }

    /// At full speed.
    pub fn is_up_to_speed(&self) -> bool {
        self.speed >= 1.0
    }
}

/// How far something has slid, 0 to 1, moving at an even pace towards
/// `out` (1) or back (0) over `seconds`. Pure.
pub fn slide(amount: f32, out: bool, dt: f32, seconds: f32) -> f32 {
    let step = if seconds > 0.0 { dt / seconds } else { 1.0 };
    if out {
        (amount + step).min(1.0)
    } else {
        (amount - step).max(0.0)
    }
}

/// A label without a cover: the theme's red with its gold ring.
pub fn plain(look: &Records) -> RecordLabel {
    RecordLabel {
        color: look.plain_label,
        ring: look.plain_ring,
        mark: true,
        cover: None,
    }
}

/// A label showing the cover in `slot`, over the plain one while it isn't
/// there yet.
pub fn cover(look: &Records, slot: Option<usize>) -> RecordLabel {
    match slot {
        Some(slot) => RecordLabel {
            mark: false,
            cover: Some((slot, 1.0)),
            ..plain(look)
        },
        None => plain(look),
    }
}

/// A label in one colour, such as a player's, with the mark to see it turn.
pub fn colored(color: Rgba) -> RecordLabel {
    RecordLabel {
        color,
        ring: Rgba::TRANSPARENT,
        mark: true,
        cover: None,
    }
}

/// Draws a record centred on `centre`, `diameter` across, its label
/// `label_part` of that and turned by `angle`.
pub fn draw(
    list: &mut DrawList,
    look: &Records,
    (centre, diameter, label_part): ((f32, f32), f32, f32),
    label: RecordLabel,
    angle: f32,
    alpha: f32,
) {
    list.record(
        &shader_look(look),
        &Record {
            centre,
            diameter,
            label_part,
            angle,
            label,
            alpha,
            only_label: false,
        },
    );
}

/// Draws only a label (and the hole) over a record drawn already: the
/// next one fading in, `alpha` 0 to 1.
pub fn draw_label(
    list: &mut DrawList,
    look: &Records,
    (centre, diameter, label_part): ((f32, f32), f32, f32),
    label: RecordLabel,
    angle: f32,
    alpha: f32,
) {
    list.record(
        &shader_look(look),
        &Record {
            centre,
            diameter,
            label_part,
            angle,
            label,
            alpha,
            only_label: true,
        },
    );
}

fn shader_look(look: &Records) -> RecordLook {
    RecordLook {
        disc: look.disc,
        groove: look.groove,
        rim: look.rim,
        streak: look.streak,
        hole: look.hole,
        mark: look.mark,
        groove_spacing: look.groove_spacing,
        hole_size: look.hole_size,
        mark_size: look.mark_size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    fn look() -> Records {
        Theme::jukebox().records.expect("Jukebox has records")
    }

    #[test]
    fn a_record_comes_up_to_speed_and_slows_to_a_stop() {
        let look = look();
        let mut spin = Spin::default();
        // 0.4 s to full speed, in 0.05 s frames.
        for _ in 0..4 {
            spin.update(0.05, true, &look);
        }
        assert!(spin.is_turning() && !spin.is_up_to_speed());
        for _ in 0..4 {
            spin.update(0.05, true, &look);
        }
        assert!(spin.is_up_to_speed());
        // At full speed, one turn in 1.8 s: 0.18 s is a tenth.
        let before = spin.angle;
        spin.update(0.09, true, &look);
        spin.update(0.09, true, &look);
        let turned = (spin.angle - before).rem_euclid(std::f32::consts::TAU);
        assert!(
            (turned - std::f32::consts::TAU / 10.0).abs() < 1e-4,
            "{turned}"
        );
        // Let go: stopped within 0.4 s, and still.
        for _ in 0..8 {
            spin.update(0.05, false, &look);
        }
        assert!(!spin.is_turning());
        let still = spin.angle;
        spin.update(0.05, false, &look);
        assert_eq!(spin.angle, still);
    }

    #[test]
    fn sliding_goes_at_an_even_pace_and_stops_at_the_ends() {
        assert_eq!(slide(0.0, true, 0.125, 0.25), 0.5);
        assert_eq!(slide(0.9, true, 0.125, 0.25), 1.0);
        assert_eq!(slide(0.5, false, 0.125, 0.25), 0.0);
        assert_eq!(slide(0.0, false, 0.125, 0.25), 0.0);
    }

    #[test]
    fn only_jukebox_has_records() {
        assert!(Theme::clean().records.is_none());
        assert!(Theme::arcade().records.is_none());
        let look = look();
        assert_eq!(look.turn_s, 1.8);
        assert_eq!(look.label, 0.36);
    }
}
