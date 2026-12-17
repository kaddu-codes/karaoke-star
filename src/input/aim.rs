//! Where a Wii Remote points: from its camera's view of the sensor bar,
//! its accelerometer and its gyro (SPEC section 11, Pointing). Pure.
//!
//! The camera sees the bar's two lights as dots in a 1024x768 image, with
//! x to the right and y up. Turning the remote right moves them left;
//! tilting it up moves them down. Their midpoint, mirrored, is where the
//! remote points. Twisting the remote turns the dots' pair by the same
//! angle, which is undone; the accelerometer tells which way is up, as a
//! pair alone looks the same upside down. The gyro moves the pointer
//! between camera readings and while the dots are out of view.

/// The camera's image, in its own pixels.
const CAMERA: (f32, f32) = (1024.0, 768.0);
/// Camera pixels the dots move per gyro unit and second, the same for
/// turning and tilting. Measured on a Wii Remote Plus over 0.3 s windows.
const GYRO_TO_CAMERA: f32 = 0.12;
/// The pointer stays this long after the dots go out of view, moved by the
/// gyro; without a gyro only briefly, to bridge a missed reading.
const GYRO_HOLD_S: f64 = 1.0;
const CAMERA_HOLD_S: f64 = 0.1;
/// How much of each camera reading is taken: less with a gyro, whose
/// motion is smoother.
const CAMERA_WEIGHT_WITH_GYRO: f32 = 0.3;
const CAMERA_WEIGHT: f32 = 0.5;
/// A reading this far from where the pointer was is taken whole: it is a
/// fast move, or other dots, not noise.
const JUMP: f32 = 80.0;
/// The remote is still when no gyro axis moves more than this within
/// `STILL_S`; the mean then is the gyro's zero.
const STILL_SPREAD: f32 = 400.0;
const STILL_S: f64 = 1.0;
/// Larger gyro readings are the start-up garbage some remotes send.
const GYRO_LIMIT: f32 = 50_000.0;
/// The pointer hides this far outside the window, as a fraction of it, and
/// stays at its edge until then.
const MARGIN: f32 = 0.1;
/// A setup whose sweep across the window is outside this, in window
/// widths per bar width, was not pointed at the targets.
const SCALES: std::ops::RangeInclusive<f32> = 0.03..=3.0;

/// How a remote's aim maps to the window: learned on the setup screen
/// from two targets. Aim is measured in bar widths, as the camera sees the
/// bar, so it holds at any distance from the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Calibration {
    pub x_scale: f32,
    pub x_offset: f32,
    pub y_scale: f32,
    pub y_offset: f32,
}

impl Default for Calibration {
    /// Before any setup: the window five bar widths wide, the bar below it.
    fn default() -> Calibration {
        Calibration {
            x_scale: 0.2,
            x_offset: 0.5,
            y_scale: 0.2 * 16.0 / 9.0,
            y_offset: 1.0,
        }
    }
}

impl Calibration {
    /// Where aim `(u, v)` points, as fractions of the window.
    pub fn apply(&self, (u, v): (f32, f32)) -> (f32, f32) {
        (
            self.x_offset + self.x_scale * u,
            self.y_offset - self.y_scale * v,
        )
    }

    /// From two targets, each the aim measured and the place in the window
    /// it was pointed at. `None` if they don't make sense: the same aim
    /// for both, or one the wrong way round.
    pub fn from_targets(
        (aim_a, at_a): ((f32, f32), (f32, f32)),
        (aim_b, at_b): ((f32, f32), (f32, f32)),
    ) -> Option<Calibration> {
        let fit = |aim_a: f32, aim_b: f32, at_a: f32, at_b: f32| {
            let scale = (at_b - at_a) / (aim_b - aim_a);
            (scale.is_finite() && SCALES.contains(&scale)).then_some((scale, at_a - scale * aim_a))
        };
        let (x_scale, x_offset) = fit(aim_a.0, aim_b.0, at_a.0, at_b.0)?;
        // Up is +y in aim, down in the window.
        let (y_scale, y_offset) = fit(-aim_a.1, -aim_b.1, at_a.1, at_b.1)?;
        Some(Calibration {
            x_scale,
            x_offset,
            y_scale,
            y_offset,
        })
    }
}

/// What the gyro did while the remote was still, for its zero.
#[derive(Debug, Clone, Copy)]
struct Still {
    since: f64,
    sum: [f64; 3],
    count: u32,
    min: [f32; 3],
    max: [f32; 3],
}

impl Still {
    fn new(since: f64) -> Still {
        Still {
            since,
            sum: [0.0; 3],
            count: 0,
            min: [f32::MAX; 3],
            max: [f32::MIN; 3],
        }
    }
}

/// One remote's aim, updated by its readings.
#[derive(Debug, Clone)]
pub struct Aim {
    /// The dots the camera saw last, and when.
    dots: Vec<(f32, f32)>,
    dots_at: f64,
    /// Where the dots' midpoint is, in camera pixels.
    mid: Option<(f32, f32)>,
    /// From one dot to the other, as last seen.
    pair: Option<(f32, f32)>,
    /// When the camera last saw a dot, in seconds.
    seen_at: f64,
    /// The accelerometer: gravity, while the remote is held steady.
    gravity: Option<[f32; 3]>,
    /// The gyro's zero, once the remote was still for a moment.
    zero: Option<[f32; 3]>,
    still: Option<Still>,
    gyro_at: Option<f64>,
}

impl Default for Aim {
    fn default() -> Aim {
        Aim::new()
    }
}

impl Aim {
    pub fn new() -> Aim {
        Aim {
            dots: Vec::new(),
            dots_at: f64::NEG_INFINITY,
            mid: None,
            pair: None,
            seen_at: f64::NEG_INFINITY,
            gravity: None,
            zero: None,
            still: None,
            gyro_at: None,
        }
    }

    /// The dots the camera sees now, in its pixels; none when it sees no
    /// light. `now` is in seconds.
    pub fn camera(&mut self, dots: &[(f32, f32)], now: f64) {
        self.dots = dots.to_vec();
        self.dots_at = now;
        let measured = match dots {
            [] => return,
            [one] => {
                // One light out of view: the other is a pair's width away.
                let (Some((px, py)), Some(guess)) = (self.pair, self.mid) else {
                    return;
                };
                let a = (one.0 + px / 2.0, one.1 + py / 2.0);
                let b = (one.0 - px / 2.0, one.1 - py / 2.0);
                if distance(a, guess) < distance(b, guess) {
                    a
                } else {
                    b
                }
            }
            _ => {
                let (a, b) = self.best_pair(dots);
                self.pair = Some((b.0 - a.0, b.1 - a.1));
                ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
            }
        };
        let weight = if self.zero.is_some() {
            CAMERA_WEIGHT_WITH_GYRO
        } else {
            CAMERA_WEIGHT
        };
        self.mid = Some(match self.mid {
            Some(mid) if distance(mid, measured) < JUMP => (
                mid.0 + (measured.0 - mid.0) * weight,
                mid.1 + (measured.1 - mid.1) * weight,
            ),
            _ => measured,
        });
        self.seen_at = now;
    }

    /// Of more than two dots (a reflection, a window), the pair nearest
    /// to the last midpoint.
    fn best_pair(&self, dots: &[(f32, f32)]) -> ((f32, f32), (f32, f32)) {
        let mut best = (dots[0], dots[1]);
        let Some(mid) = self.mid else {
            return best;
        };
        let mut best_cost = f32::MAX;
        for (i, a) in dots.iter().enumerate() {
            for b in &dots[i + 1..] {
                let cost = distance(((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), mid);
                if cost < best_cost {
                    best_cost = cost;
                    best = (*a, *b);
                }
            }
        }
        best
    }

    /// The accelerometer's reading: x to the right, y along the remote,
    /// z up through its buttons.
    pub fn accel(&mut self, reading: [f32; 3]) {
        self.gravity = Some(reading);
    }

    /// The gyro's reading: turning (right is positive), twisting, tilting
    /// (up is positive), in the kernel's units. `now` is in seconds.
    pub fn gyro(&mut self, rates: [f32; 3], now: f64) {
        if rates.iter().any(|r| r.abs() > GYRO_LIMIT) {
            return;
        }
        self.learn_zero(rates, now);
        if let (Some(zero), Some(at), Some(mid)) = (self.zero, self.gyro_at, &mut self.mid) {
            let dt = (now - at).clamp(0.0, 0.1) as f32;
            mid.0 -= GYRO_TO_CAMERA * (rates[0] - zero[0]) * dt;
            mid.1 -= GYRO_TO_CAMERA * (rates[2] - zero[2]) * dt;
        }
        self.gyro_at = Some(now);
    }

    /// While the remote lies or is held still, its gyro's mean is its zero.
    fn learn_zero(&mut self, rates: [f32; 3], now: f64) {
        let still = self.still.get_or_insert_with(|| Still::new(now));
        for axis in 0..3 {
            still.min[axis] = still.min[axis].min(rates[axis]);
            still.max[axis] = still.max[axis].max(rates[axis]);
            still.sum[axis] += f64::from(rates[axis]);
        }
        still.count += 1;
        if (0..3).any(|a| still.max[a] - still.min[a] > STILL_SPREAD) {
            *still = Still::new(now);
        } else if now - still.since >= STILL_S {
            let n = f64::from(still.count);
            self.zero = Some(still.sum.map(|s| (s / n) as f32));
            *still = Still::new(now);
        }
    }

    /// How far the remote is twisted, in radians, clockwise as seen from
    /// behind it.
    fn twist(&self) -> f32 {
        let Some((px, py)) = self.pair else {
            return 0.0;
        };
        // The pair's angle, either way round.
        let mut angle = py.atan2(px);
        if angle > std::f32::consts::FRAC_PI_2 {
            angle -= std::f32::consts::PI;
        } else if angle <= -std::f32::consts::FRAC_PI_2 {
            angle += std::f32::consts::PI;
        }
        // Gravity says which way round.
        if let Some([gx, _, gz]) = self.gravity
            && gx.hypot(gz) > 1.0
        {
            let up = gx.atan2(gz);
            let flipped = angle + std::f32::consts::PI * if angle > 0.0 { -1.0 } else { 1.0 };
            if angle_between(flipped, up) < angle_between(angle, up) {
                angle = flipped;
            }
        }
        angle
    }

    /// The dots the camera sees now, in its pixels: for the setup screen.
    pub fn dots(&self, now: f64) -> &[(f32, f32)] {
        if now - self.dots_at <= CAMERA_HOLD_S {
            &self.dots
        } else {
            &[]
        }
    }

    /// Where the remote aims, in bar widths from the camera's centre: x to
    /// the right, y up; `None` when it hasn't seen the bar for too long.
    pub fn aim(&self, now: f64) -> Option<(f32, f32)> {
        let hold = if self.zero.is_some() {
            GYRO_HOLD_S
        } else {
            CAMERA_HOLD_S
        };
        if now - self.seen_at > hold {
            return None;
        }
        let (mx, my) = self.mid?;
        let (px, py) = self.pair?;
        let (ox, oy) = (mx - CAMERA.0 / 2.0, my - CAMERA.1 / 2.0);
        let (sin, cos) = self.twist().sin_cos();
        let (ox, oy) = (ox * cos + oy * sin, -ox * sin + oy * cos);
        let bar = px.hypot(py).max(10.0);
        // Mirrored: the dots move left and down as the remote turns right
        // and up.
        Some((-ox / bar, -oy / bar))
    }

    /// Where the remote points now, as fractions of the window from its
    /// top left; `None` when it doesn't point at the window, or hasn't
    /// seen the bar for too long. Just past an edge it stays at the edge.
    pub fn pointer(&self, now: f64, calibration: &Calibration) -> Option<(f32, f32)> {
        let (x, y) = calibration.apply(self.aim(now)?);
        let inside = |v: f32| (-MARGIN..=1.0 + MARGIN).contains(&v);
        (inside(x) && inside(y)).then_some((x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
    }
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The difference between two angles, ignoring whole turns.
fn angle_between(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(std::f32::consts::TAU);
    d.min(std::f32::consts::TAU - d)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bar seen 104 pixels wide, as in the measurement.
    const BAR: f32 = 104.0;

    fn guess() -> Calibration {
        Calibration::default()
    }

    /// The two dots for pointing at window fraction `(x, y)` before any
    /// setup, twisted clockwise by `twist` radians.
    fn dots_for(x: f32, y: f32, twist: f32) -> Vec<(f32, f32)> {
        let c = guess();
        // The inverse of `pointer`.
        let ox = -(x - c.x_offset) / c.x_scale * BAR;
        let oy = (y - c.y_offset) / c.y_scale * BAR;
        let (sin, cos) = twist.sin_cos();
        let rotate = |(a, b): (f32, f32)| (a * cos - b * sin, a * sin + b * cos);
        let (cx, cy) = rotate((ox, oy));
        let (hx, hy) = rotate((BAR / 2.0, 0.0));
        let centre = (CAMERA.0 / 2.0 + cx, CAMERA.1 / 2.0 + cy);
        vec![
            (centre.0 - hx, centre.1 - hy),
            (centre.0 + hx, centre.1 + hy),
        ]
    }

    fn close(a: Option<(f32, f32)>, b: (f32, f32)) -> bool {
        a.is_some_and(|a| distance(a, b) < 0.01)
    }

    /// Gravity for a remote twisted clockwise by `twist` radians.
    fn gravity(twist: f32) -> [f32; 3] {
        [100.0 * twist.sin(), 0.0, 100.0 * twist.cos()]
    }

    #[test]
    fn points_where_the_dots_say() {
        let mut aim = Aim::new();
        aim.accel(gravity(0.0));
        aim.camera(&dots_for(0.5, 0.5, 0.0), 0.0);
        assert!(close(aim.pointer(0.0, &guess()), (0.5, 0.5)));
        // A new remote: no smoothing from the first reading.
        let mut aim = Aim::new();
        aim.camera(&dots_for(0.2, 0.7, 0.0), 0.0);
        assert!(close(aim.pointer(0.0, &guess()), (0.2, 0.7)));
    }

    #[test]
    fn turning_right_and_tilting_up_move_it_right_and_up() {
        let mut aim = Aim::new();
        aim.camera(&dots_for(0.5, 0.5, 0.0), 0.0);
        let (x, y) = (dots_for(0.5, 0.5, 0.0)[0], dots_for(0.5, 0.5, 0.0)[1]);
        // As measured: turning right moves the dots left, tilting up moves
        // them down.
        aim.camera(&[(x.0 - 20.0, x.1 - 20.0), (y.0 - 20.0, y.1 - 20.0)], 0.01);
        let (px, py) = aim.pointer(0.01, &guess()).expect("pointing");
        assert!(px > 0.5 && py < 0.5, "{px} {py}");
    }

    #[test]
    fn twisting_the_remote_does_not_move_it() {
        for twist in [0.4_f32, -0.9, 1.5] {
            let mut aim = Aim::new();
            aim.accel(gravity(twist));
            aim.camera(&dots_for(0.3, 0.6, twist), 0.0);
            let at = aim.pointer(0.0, &guess());
            assert!(close(at, (0.3, 0.6)), "{twist}: {at:?}");
        }
    }

    #[test]
    fn upside_down_is_told_apart_by_gravity() {
        let twist = std::f32::consts::PI - 0.2;
        let mut aim = Aim::new();
        aim.accel(gravity(twist));
        aim.camera(&dots_for(0.3, 0.6, twist), 0.0);
        assert!(close(aim.pointer(0.0, &guess()), (0.3, 0.6)));
    }

    #[test]
    fn two_targets_set_it_up() {
        // Measured aim at a target near the top left and one near the
        // bottom right: right and down are +x and -y.
        let a = ((-1.2, 0.9), (0.15, 0.15));
        let b = ((1.6, -0.5), (0.85, 0.85));
        let c = Calibration::from_targets(a, b).expect("sensible");
        assert!(distance(c.apply(a.0), a.1) < 1e-5);
        assert!(distance(c.apply(b.0), b.1) < 1e-5);
        assert!(distance(c.apply((0.2, 0.2)), (0.5, 0.5)) < 1e-5);
        // Not pointed at the targets: refused.
        assert_eq!(Calibration::from_targets(a, a), None);
        assert_eq!(Calibration::from_targets(a, ((-2.0, -0.5), b.1)), None);
    }

    #[test]
    fn just_past_an_edge_it_stays_at_the_edge() {
        let mut aim = Aim::new();
        aim.camera(&dots_for(1.05, 0.5, 0.0), 0.0);
        assert!(close(aim.pointer(0.0, &guess()), (1.0, 0.5)));
    }

    #[test]
    fn hides_when_pointing_off_the_window() {
        let mut aim = Aim::new();
        aim.camera(&dots_for(1.3, 0.5, 0.0), 0.0);
        assert_eq!(aim.pointer(0.0, &guess()), None);
    }

    #[test]
    fn one_dot_is_enough_once_the_pair_is_known() {
        let mut aim = Aim::new();
        aim.camera(&dots_for(0.5, 0.5, 0.0), 0.0);
        let left = dots_for(0.5, 0.5, 0.0)[0];
        aim.camera(&[left], 0.01);
        assert!(close(aim.pointer(0.01, &guess()), (0.5, 0.5)));
        // Without a pair first, one dot says nothing.
        let mut aim = Aim::new();
        aim.camera(&[left], 0.0);
        assert_eq!(aim.pointer(0.0, &guess()), None);
    }

    #[test]
    fn small_jitter_is_smoothed() {
        let mut aim = Aim::new();
        aim.camera(&dots_for(0.5, 0.5, 0.0), 0.0);
        let shaken: Vec<_> = dots_for(0.5, 0.5, 0.0)
            .iter()
            .map(|(x, y)| (x + 10.0, *y))
            .collect();
        aim.camera(&shaken, 0.01);
        let (x, _) = aim.pointer(0.01, &guess()).expect("pointing");
        let unsmoothed = 0.5 - 10.0 / BAR * guess().x_scale;
        assert!(x > unsmoothed && x < 0.5, "{x}");
    }

    /// Feeds a still gyro for long enough to learn its zero.
    fn settle(aim: &mut Aim, zero: [f32; 3], from: f64) -> f64 {
        let mut t = from;
        while t < from + STILL_S + 0.1 {
            aim.gyro(zero, t);
            t += 0.01;
        }
        t
    }

    #[test]
    fn learns_the_gyros_zero_while_still() {
        let zero = [205.0, 374.0, -680.0];
        let mut aim = Aim::new();
        aim.camera(&dots_for(0.5, 0.5, 0.0), 0.0);
        let t = settle(&mut aim, zero, 0.0);
        aim.camera(&dots_for(0.5, 0.5, 0.0), t);
        let before = aim.pointer(t, &guess()).expect("pointing");
        // Holding still moves nothing, though the readings aren't zero.
        let mut t2 = t;
        for _ in 0..50 {
            t2 += 0.01;
            aim.gyro(zero, t2);
        }
        assert!(close(aim.pointer(t2, &guess()), before));
    }

    #[test]
    fn the_gyro_carries_it_while_the_bar_is_out_of_view() {
        let zero = [0.0; 3];
        let mut aim = Aim::new();
        aim.camera(&dots_for(0.5, 0.5, 0.0), 0.0);
        let mut t = settle(&mut aim, zero, 0.0);
        aim.camera(&dots_for(0.5, 0.5, 0.0), t);
        let seen = t;
        // Turning right for half a second, the camera seeing nothing.
        while t < seen + 0.5 {
            t += 0.01;
            aim.gyro([300.0, 0.0, 0.0], t);
        }
        let (x, _) = aim.pointer(t, &guess()).expect("still shown");
        assert!(x > 0.5, "{x}");
        // After a second without the bar it hides.
        assert_eq!(aim.pointer(seen + 1.1, &guess()), None);
    }

    #[test]
    fn without_a_gyro_it_hides_soon() {
        let mut aim = Aim::new();
        aim.camera(&dots_for(0.5, 0.5, 0.0), 0.0);
        assert!(aim.pointer(0.05, &guess()).is_some());
        assert_eq!(aim.pointer(0.2, &guess()), None);
    }

    #[test]
    fn start_up_garbage_from_the_gyro_is_ignored() {
        let mut aim = Aim::new();
        aim.gyro([58_878.0, 137_659.0, -132_013.0], 0.0);
        let t = settle(&mut aim, [200.0, 300.0, -600.0], 0.01);
        assert!(t > 0.0);
        let zero = aim.zero.expect("learned");
        assert!((zero[0] - 200.0).abs() < 1.0);
    }

    /// Replays a recording of a real remote: `KS_WIIMOTE_CSV` names a file
    /// of `t,phase,dev,code,value` rows (dev `ir`, `acc` or `mp`, as the
    /// kernel reports them) and prints where it pointed at each phase's end.
    #[test]
    #[ignore = "needs KS_WIIMOTE_CSV"]
    fn replays_a_recording() {
        let Ok(path) = std::env::var("KS_WIIMOTE_CSV") else {
            return;
        };
        let csv = std::fs::read_to_string(path).expect("read the recording");
        let mut aim = Aim::new();
        let (mut dots, mut acc, mut gyro) = ([1023_i32; 8], [0_i32; 3], [0_i32; 3]);
        let mut phase = 0;
        for line in csv.lines().skip(1) {
            let f: Vec<&str> = line.split(',').collect();
            let t: f64 = f[0].parse().expect("time");
            let p: u32 = f[1].parse().expect("phase");
            let code: usize = f[3].parse().expect("code");
            let value: i32 = f[4].parse().expect("value");
            if p != phase {
                println!("phase {phase}: {:?}", aim.pointer(t, &guess()));
                phase = p;
            }
            match f[2] {
                "ir" if (16..24).contains(&code) => {
                    dots[code - 16] = value;
                    let seen: Vec<(f32, f32)> = dots
                        .chunks(2)
                        .filter(|c| c[0] != 1023 && c[1] != 1023)
                        .map(|c| (c[0] as f32, c[1] as f32))
                        .collect();
                    aim.camera(&seen, t);
                }
                "acc" if (3..6).contains(&code) => {
                    acc[code - 3] = value;
                    aim.accel(acc.map(|v| v as f32));
                }
                "mp" if (3..6).contains(&code) => {
                    gyro[code - 3] = value;
                    aim.gyro(gyro.map(|v| v as f32), t);
                }
                _ => {}
            }
        }
    }
}
