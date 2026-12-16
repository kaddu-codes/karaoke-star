//! Sparkles: small glowing dots that fly out, fall and fade. On golden notes
//! while singing (SPEC section 8) and around the crown on the results
//! screen. The motion follows the design files: each spark leaves at a
//! random angle and speed, drifts with the notes, falls, and fades as
//! `1 - age²`.
//!
//! Positions in design units; `draw_at` draws them. Moved by frame time,
//! which is fine for decoration (rule 1 is about song time).

use crate::gpu::draw::{DrawList, Shape};
use crate::store::settings::SparkleLevel;
use crate::theme::Sparkles as SparkleTheme;

/// While a golden note is hit, one spark this often.
const STREAM_EVERY_S: f64 = 0.04;
/// Stream sparks: speed (design units per second) and life (seconds), each
/// a minimum plus a random part.
const STREAM_SPEED: (f32, f32) = (30.0, 90.0);
const STREAM_LIFE: (f32, f32) = (0.6, 0.6);
/// A burst at the end of a whole golden note: more, and twice as fast.
const BURST_COUNT: usize = 22;
const BURST_POWER: f32 = 2.0;
/// How fast sparks fall, design units per second squared.
const GRAVITY: f32 = 100.0;
/// The crown's landing on the results screen.
const CROWN_COUNT: usize = 44;
const CROWN_SPEED: (f32, f32) = (60.0, 130.0);
const CROWN_LIFE: (f32, f32) = (0.9, 0.9);
const CROWN_GRAVITY: f32 = 120.0;
/// Crown sparks don't all leave at once: spread over this long.
const CROWN_SPREAD_S: f32 = 0.5;
/// Bubbles rise this much as fast as sparks fall.
const BUBBLE_LIFT: f32 = 0.6;
/// Never more than this many at once.
const MOST: usize = 400;
/// "Subtle" keeps one spark in this many.
const SUBTLE_EVERY: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spark {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    /// Which of the theme's colours.
    pub color: usize,
    vx: f32,
    vy: f32,
    gravity: f32,
    /// Negative until it appears.
    age: f32,
    life: f32,
}

impl Spark {
    /// How far it has turned, in radians: stars spin as they fly.
    pub fn angle(&self) -> f32 {
        (self.color as f32 * 0.7 + self.age * 2.3).rem_euclid(std::f32::consts::TAU)
    }

    /// 1 when new, 0 at the end of its life.
    pub fn opacity(&self) -> f32 {
        let q = (self.age / self.life).clamp(0.0, 1.0);
        1.0 - q * q
    }
}

#[derive(Debug, Clone, Default)]
pub struct Sparkles {
    sparks: Vec<Spark>,
    seed: u32,
    /// When each player's stream last gave a spark, in song time.
    last_stream_s: [Option<f64>; 4],
    /// The "Sparkles" setting; `Full` by default.
    level: SparkleLevel,
    /// Sparks asked for, to keep every third with `Subtle`.
    asked: u32,
}

impl Sparkles {
    /// Off clears what is flying; Subtle and Off apply to new sparks.
    pub fn level(&self) -> SparkleLevel {
        self.level
    }

    pub fn set_level(&mut self, level: SparkleLevel) {
        self.level = level;
        if level == SparkleLevel::Off {
            self.sparks.clear();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.sparks.is_empty()
    }

    /// The sparks that can be seen now.
    pub fn iter(&self) -> impl Iterator<Item = &Spark> {
        self.sparks.iter().filter(|s| s.age >= 0.0)
    }

    /// Player `slot` hits a golden note at `x`, `y`: a spark every
    /// `STREAM_EVERY_S` of song time. `drift` moves sparks left with the
    /// notes, in design units per second.
    pub fn stream(
        &mut self,
        slot: usize,
        x: f32,
        y: f32,
        song_s: f64,
        drift: f32,
        theme: &SparkleTheme,
    ) {
        let slot = slot.min(3);
        // A long gap or a jump back: start the stream afresh.
        if self.last_stream_s[slot].is_some_and(|l| song_s < l || song_s - l > 1.0) {
            self.last_stream_s[slot] = None;
        }
        let Some(mut last) = self.last_stream_s[slot] else {
            self.last_stream_s[slot] = Some(song_s);
            self.add(
                x,
                y,
                1.0,
                STREAM_SPEED,
                STREAM_LIFE,
                GRAVITY,
                drift,
                0.0,
                theme,
            );
            return;
        };
        // Exactly every 40 ms, however long the frames are.
        while song_s - last >= STREAM_EVERY_S - 1e-9 {
            last += STREAM_EVERY_S;
            self.add(
                x,
                y,
                1.0,
                STREAM_SPEED,
                STREAM_LIFE,
                GRAVITY,
                drift,
                0.0,
                theme,
            );
        }
        self.last_stream_s[slot] = Some(last);
    }

    /// A whole golden note was hit.
    pub fn burst(&mut self, x: f32, y: f32, drift: f32, theme: &SparkleTheme) {
        for _ in 0..BURST_COUNT {
            self.add(
                x,
                y,
                BURST_POWER,
                STREAM_SPEED,
                STREAM_LIFE,
                GRAVITY,
                drift,
                0.0,
                theme,
            );
        }
    }

    /// The crown landed at `x`, `y`.
    pub fn crown(&mut self, x: f32, y: f32, theme: &SparkleTheme) {
        for _ in 0..CROWN_COUNT {
            let delay = self.random() * CROWN_SPREAD_S;
            self.add(
                x,
                y,
                1.0,
                CROWN_SPEED,
                CROWN_LIFE,
                CROWN_GRAVITY,
                0.0,
                delay,
                theme,
            );
        }
    }

    /// Moves everything on by `dt` seconds and forgets sparks that faded.
    pub fn update(&mut self, dt: f64) {
        let dt = dt as f32;
        for spark in &mut self.sparks {
            let was = spark.age;
            spark.age += dt;
            if spark.age <= 0.0 {
                continue;
            }
            // Only the part of `dt` after it appeared moves it.
            let moving = spark.age - was.max(0.0);
            spark.x += spark.vx * moving;
            spark.y += spark.vy * moving + 0.5 * spark.gravity * moving * moving;
            spark.vy += spark.gravity * moving;
        }
        self.sparks.retain(|s| s.age < s.life);
    }

    pub fn clear(&mut self) {
        self.sparks.clear();
        self.last_stream_s = [None; 4];
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        x: f32,
        y: f32,
        power: f32,
        speed: (f32, f32),
        life: (f32, f32),
        gravity: f32,
        drift: f32,
        delay: f32,
        theme: &SparkleTheme,
    ) {
        self.asked = self.asked.wrapping_add(1);
        let kept = match self.level {
            SparkleLevel::Full => true,
            SparkleLevel::Subtle => self.asked.is_multiple_of(SUBTLE_EVERY),
            SparkleLevel::Off => false,
        };
        if !kept || self.sparks.len() >= MOST {
            return;
        }
        let angle = self.random() * std::f32::consts::TAU;
        let speed = (speed.0 + self.random() * speed.1) * power;
        let life = life.0 + self.random() * life.1;
        let size = theme.min_size + self.random() * (theme.max_size - theme.min_size).max(0.0);
        let color = self.next() as usize % theme.colors.len().max(1);
        // Bubbles rise where sparks fall.
        let gravity = if theme.shape == "bubble" {
            -gravity * BUBBLE_LIFT
        } else {
            gravity
        };
        self.sparks.push(Spark {
            x,
            y,
            size,
            color,
            vx: angle.cos() * speed - drift,
            vy: angle.sin() * speed,
            gravity,
            age: -delay,
            life,
        });
    }

    /// A simple pseudo-random number generator: the look only needs variety.
    fn next(&mut self) -> u32 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.seed >> 8
    }

    /// 0 to 1.
    fn random(&mut self) -> f32 {
        self.next() as f32 / (1u32 << 24) as f32
    }
}

/// Draws the sparks, moved by `origin`: glowing dots, or four-pointed stars
/// when the theme's `shape` is "star".
pub fn draw_at(
    list: &mut DrawList,
    sparkles: &Sparkles,
    theme: &SparkleTheme,
    (ox, oy): (f32, f32),
) {
    let stars = theme.shape == "star";
    let bubbles = theme.shape == "bubble";
    for spark in sparkles.iter() {
        let opacity = spark.opacity();
        let color = theme.colors[spark.color % theme.colors.len().max(1)].faded(opacity);
        let (x, y, size) = (spark.x + ox, spark.y + oy, spark.size);
        if stars {
            list.sparkle_star((x, y), size, spark.angle(), color);
            continue;
        }
        if bubbles {
            let glow = (theme.glow_radius, theme.glow.faded(opacity * 0.5));
            crate::ui::neon::bubble(list, (x, y), size / 2.0, color, glow);
            continue;
        }
        let shape = Shape::rounded(color, size / 2.0)
            .with_glow(theme.glow_radius, theme.glow.faded(opacity));
        list.rect(x - size / 2.0, y - size / 2.0, size, size, &shape);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    #[test]
    fn a_stream_gives_a_spark_every_40_ms_of_song_time() {
        let theme = Theme::clean().sparkles;
        let mut sparkles = Sparkles::default();
        for i in 0..100 {
            sparkles.stream(0, 320.0, 200.0, f64::from(i) * 0.01, 90.0, &theme);
        }
        assert_eq!(sparkles.iter().count(), 25);
        // Frames of 16.7 ms don't slow it down.
        let mut sparkles = Sparkles::default();
        for i in 0..60 {
            sparkles.stream(0, 320.0, 200.0, f64::from(i) / 60.0, 90.0, &theme);
        }
        assert_eq!(sparkles.iter().count(), 25);
    }

    #[test]
    fn sparks_fall_drift_and_fade_away() {
        let theme = Theme::clean().sparkles;
        let mut sparkles = Sparkles::default();
        sparkles.burst(320.0, 200.0, 90.0, &theme);
        assert_eq!(sparkles.iter().count(), BURST_COUNT);
        for _ in 0..30 {
            sparkles.update(0.01);
        }
        let mean_y: f32 = sparkles.iter().map(|s| s.y).sum::<f32>() / BURST_COUNT as f32;
        let mean_x: f32 = sparkles.iter().map(|s| s.x).sum::<f32>() / BURST_COUNT as f32;
        assert!(mean_y > 200.0, "falls: {mean_y}");
        assert!(mean_x < 320.0, "drifts left: {mean_x}");
        assert!(sparkles.iter().all(|s| s.opacity() < 1.0));
        for _ in 0..200 {
            sparkles.update(0.01);
        }
        assert!(sparkles.is_empty());
    }

    #[test]
    fn subtle_keeps_a_third_and_off_none() {
        let theme = Theme::clean().sparkles;
        let mut sparkles = Sparkles::default();
        sparkles.set_level(SparkleLevel::Subtle);
        for _ in 0..3 {
            sparkles.burst(320.0, 200.0, 90.0, &theme);
        }
        assert_eq!(sparkles.iter().count(), BURST_COUNT);
        sparkles.set_level(SparkleLevel::Off);
        assert!(sparkles.is_empty());
        sparkles.burst(320.0, 200.0, 90.0, &theme);
        assert!(sparkles.is_empty());
    }

    #[test]
    fn crown_sparks_appear_over_half_a_second() {
        let theme = Theme::clean().sparkles;
        let mut sparkles = Sparkles::default();
        sparkles.crown(100.0, 100.0, &theme);
        let at_once = sparkles.iter().count();
        sparkles.update(0.6);
        assert!(at_once < CROWN_COUNT / 4, "{at_once}");
        assert!(sparkles.iter().count() > CROWN_COUNT / 2);
    }
}
