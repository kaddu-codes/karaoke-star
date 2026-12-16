//! The start screen, SPEC section 8 "Start", design `01`: the theme's
//! scene, the logo and title, a pulsing "Press Start", and a short melody in
//! the player colours that scrolls past and is sung by a marker, with
//! sparkles on its golden notes. Any confirm or start button goes on;
//! holding Back quits.
//!
//! Nothing here plays sound, so the animation runs on frame time: it is
//! decoration (rule 1 is about song time).

use crate::gpu::draw::{DrawList, MarkerShape, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::input::glyphs::{Glyph, Symbols};
use crate::input::{Action, Press};
use crate::library::thumbs::Picture;
use crate::screens::covers::Covers;
use crate::screens::sparkles::{self, Sparkles};
use crate::store::settings::Language;
use crate::strings;
use crate::theme::{SceneShape, Theme};
use crate::ui::key_caps::KeyCaps;
use crate::ui::widgets::{self, KeyOn};

/// Holding Back this long quits.
pub const HOLD_TO_QUIT_S: f64 = 1.0;
/// Back repeats every 90 ms after 350 ms (SPEC section 11): a gap longer
/// than this means it was let go.
const HELD_GAP_S: f64 = 0.4;

/// The melody's notes: start and length in seconds, height (0 to 10) and
/// whether it is golden. It loops every `LOOP_S`. From the design.
const TUNE: [(f64, f64, f32, bool); 16] = [
    (0.0, 0.8, 3.0, false),
    (0.95, 0.5, 5.0, false),
    (1.6, 0.5, 6.0, false),
    (2.25, 1.3, 8.0, true),
    (3.8, 0.5, 6.0, false),
    (4.45, 0.5, 5.0, false),
    (5.1, 1.1, 3.0, false),
    (6.5, 0.5, 2.0, false),
    (7.15, 0.5, 4.0, false),
    (7.8, 0.7, 5.0, false),
    (8.65, 1.6, 10.0, true),
    (10.5, 0.5, 8.0, false),
    (11.15, 0.5, 6.0, false),
    (11.8, 1.2, 5.0, false),
    (13.3, 0.6, 3.0, false),
    (14.05, 1.5, 1.0, false),
];
const LOOP_S: f64 = 16.0;
/// Where the melody starts, as in the design's still.
const FIRST_T: f64 = 3.1;
/// The space between bars that follow each other, in design units.
const BAR_GAP: f32 = 5.0;
/// The height the tune's 0 sits at, in steps from the band's top.
const BASE_STEPS: f32 = 150.0 / 13.0;
/// "Press Start" pulses at this rate (radians per second).
const PULSE_RATE: f64 = 2.6;

/// One bar of the melody on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// Left edge, relative to the marker, and width, in seconds times speed.
    pub x: f32,
    pub width: f32,
    /// Height of the tune, 0 to 10.
    pub height: f32,
    /// How much is sung, 0 to 1.
    pub filled: f32,
    /// Which bar of the tune: picks its colour.
    pub index: usize,
    pub golden: bool,
}

/// The bars around time `t` (0 to `LOOP_S`), the loop repeated on both
/// sides. `speed` is design units per second; positions are relative to
/// the marker. Pure.
pub fn bars(t: f64, speed: f32) -> Vec<Bar> {
    let mut out = Vec::new();
    for (index, &(start, length, height, golden)) in TUNE.iter().enumerate() {
        for loop_start in [-LOOP_S, 0.0, LOOP_S] {
            let s = start + loop_start;
            let x = ((s - t) * f64::from(speed)) as f32;
            let width = (length as f32 * speed - BAR_GAP).max(0.0);
            let filled = ((t - s) / length).clamp(0.0, 1.0) as f32;
            out.push(Bar {
                x,
                width,
                height,
                filled,
                index,
                golden,
            });
        }
    }
    out
}

/// The marker's height at `t`: on a note while it lasts, gliding to the
/// next one between notes. Pure.
pub fn marker_height(t: f64) -> f32 {
    let t = t.rem_euclid(LOOP_S);
    let next = TUNE.iter().position(|n| t < n.0 + n.1);
    let (from_h, to_h, gap_from, gap_to) = match next {
        Some(k) => {
            let previous = TUNE[(k + TUNE.len() - 1) % TUNE.len()];
            let gap_from = if k == 0 { 0.0 } else { previous.0 + previous.1 };
            (previous.2, TUNE[k].2, gap_from, TUNE[k].0)
        }
        None => {
            let last = TUNE[TUNE.len() - 1];
            (last.2, TUNE[0].2, last.0 + last.1, LOOP_S)
        }
    };
    let u = if gap_to > gap_from {
        ((t - gap_from) / (gap_to - gap_from)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let eased = (u * u * (3.0 - 2.0 * u)) as f32;
    from_h * (1.0 - eased) + to_h * eased
}

/// The golden note being sung at `t`, if any: its index in the tune.
fn golden_at(t: f64) -> Option<usize> {
    TUNE.iter()
        .position(|&(start, length, _, golden)| golden && t >= start && t < start + length)
}

/// "Press Start": its opacity and size factor at `beat` seconds. Pure.
pub fn pulse(beat: f64) -> (f32, f32) {
    let wave = (beat * PULSE_RATE).cos() as f32;
    (0.78 + 0.22 * wave, 1.0 + 0.018 * wave)
}

/// Holding Back: when it started and when a press last came.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hold {
    since: Option<(f64, f64)>,
}

impl Hold {
    /// A Back press (or its repeat) at `now`.
    pub fn press(&mut self, now: f64) {
        self.since = match self.since {
            Some((start, last)) if now - last <= HELD_GAP_S => Some((start, now)),
            _ => Some((now, now)),
        };
    }

    /// How far to quitting, 0 to 1, at `now`; 0 once let go.
    pub fn progress(&mut self, now: f64) -> f32 {
        match self.since {
            Some((_, last)) if now - last > HELD_GAP_S => {
                self.since = None;
                0.0
            }
            Some((start, _)) => ((now - start) / HOLD_TO_QUIT_S).clamp(0.0, 1.0) as f32,
            None => 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartNext {
    Stay,
    /// To the songs.
    Continue,
    Quit,
}

struct Laid {
    theme: String,
    language: Language,
    title: TextBlock,
    press: TextBlock,
    hold: TextBlock,
    to_quit: TextBlock,
}

pub struct StartScreen {
    theme: Theme,
    /// Seconds into the melody's loop, and since the screen opened.
    t: f64,
    beat: f64,
    hold: Hold,
    quit_progress: f32,
    sparkles: Sparkles,
    /// The golden note whose sparkles have burst.
    burst: Option<usize>,
    laid: Option<Laid>,
    caps: KeyCaps,
}

impl StartScreen {
    pub fn new(theme: Theme) -> StartScreen {
        StartScreen {
            theme,
            t: FIRST_T,
            beat: 0.0,
            hold: Hold::default(),
            quit_progress: 0.0,
            sparkles: Sparkles::default(),
            burst: None,
            laid: None,
            caps: KeyCaps::new(&[Glyph::Action(Action::Back)]),
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.laid = None;
        self.sparkles.clear();
    }

    /// The sparkles setting.
    pub fn set_sparkles(&mut self, level: crate::store::settings::SparkleLevel) {
        self.sparkles.set_level(level);
    }

    pub fn update(&mut self, presses: &[Press], dt: f64) -> StartNext {
        // Long frames (a stall, a hidden window) don't jump the melody.
        let dt = dt.min(0.1);
        self.beat += dt;
        let before = self.t;
        self.t = (self.t + dt) % LOOP_S;
        if self.t < before {
            self.burst = None;
        }
        for press in presses {
            match press.action {
                Action::Confirm | Action::Pause => return StartNext::Continue,
                Action::Back => self.hold.press(self.beat),
                _ => {}
            }
        }
        self.quit_progress = self.hold.progress(self.beat);
        if self.quit_progress >= 1.0 {
            return StartNext::Quit;
        }
        self.sing_sparkles(dt);
        StartNext::Stay
    }

    /// Sparkles from the marker on golden notes, and a burst at the end.
    fn sing_sparkles(&mut self, dt: f64) {
        let st = &self.theme.start;
        let y = self.melody_y(marker_height(self.t));
        let drift = st.melody_speed * 0.5;
        let sparkle_theme = &self.theme.sparkles;
        if golden_at(self.t).is_some() {
            self.sparkles
                .stream(0, 0.0, y, self.beat, drift, sparkle_theme);
        }
        let ended = TUNE
            .iter()
            .enumerate()
            .find(|(_, n)| n.3 && self.t >= n.0 + n.1 && self.t - (n.0 + n.1) < 0.2);
        if let Some((index, _)) = ended
            && self.burst != Some(index)
        {
            self.burst = Some(index);
            self.sparkles.burst(0.0, y, drift, sparkle_theme);
        }
        self.sparkles.update(dt);
    }

    /// The height of a tune height in the melody band, from the band's top.
    fn melody_y(&self, height: f32) -> f32 {
        let step = self.theme.start.melody_step;
        (BASE_STEPS - height) * step
    }

    fn lay_out(&mut self, text: &mut Text) {
        let fresh = self
            .laid
            .as_ref()
            .is_some_and(|l| l.theme == self.theme.name && l.language == strings::language());
        if fresh {
            return;
        }
        text.set_family(&self.theme.font);
        let st = &self.theme.start;
        let quit = TextStyle::new(st.quit_size, st.quit_weight);
        self.laid = Some(Laid {
            theme: self.theme.name.clone(),
            language: strings::language(),
            title: text.layout(
                crate::APP_NAME,
                TextStyle::new(st.title_size, st.title_weight),
            ),
            press: text.layout(
                strings::tr(strings::PRESS_START),
                TextStyle::new(st.press_size, st.press_weight),
            ),
            hold: text.layout(strings::tr(strings::HOLD), quit),
            to_quit: text.layout(strings::tr(strings::TO_QUIT), quit),
        });
    }

    pub fn draw(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        symbols: Symbols,
        covers: &mut Covers,
    ) {
        self.lay_out(text);
        self.caps.prepare(text, &self.theme, symbols);
        let theme = &self.theme;
        let st = &theme.start;
        // The design's 1280x720, centred on the screen.
        let left = (list.width - 1280.0) / 2.0;
        let top = list.top_offset();
        list.clear = theme.ui.ground;
        draw_scene(list, &st.scene, (left, top));
        list.rect(0.0, 0.0, list.width, list.height, &Shape::filled(st.veil));

        let Some(laid) = &self.laid else { return };
        // The logo and the title side by side, centred.
        let mut uploads = Vec::new();
        let logo = covers.slot(&Picture::Logo, &mut uploads);
        list.cover_uploads.extend(uploads);
        let logo_w = if logo.is_some() {
            st.logo_size + st.logo_gap
        } else {
            0.0
        };
        let x = (list.width - logo_w - laid.title.width) / 2.0;
        let title_y = st.title_y + top;
        if let Some(slot) = logo {
            let y = title_y + (laid.title.height - st.logo_size) / 2.0;
            list.cover((x, y, st.logo_size, st.logo_size), slot, 0.0, 1.0);
        }
        let title_x = x + logo_w;
        for (offset, color) in st.title_shadow_offsets.iter().zip(&st.title_shadows) {
            text.draw(list, &laid.title, title_x, title_y + offset, |_| *color);
        }
        text.draw(list, &laid.title, title_x, title_y, |_| st.title);

        // "Press Start", pulsing.
        let (alpha, grow) = pulse(self.beat);
        let press = &laid.press;
        let press_y = st.press_y + top;
        if let Some(fill) = st.press_fill.0 {
            let w = (press.width + 2.0 * st.press_padding_x) * grow;
            let h = (press.height + 2.0 * st.press_padding_y) * grow;
            let bx = (list.width - w) / 2.0;
            let by = press_y + press.height / 2.0 - h / 2.0;
            list.rect(
                bx,
                by,
                w,
                h,
                &Shape::rounded(fill.faded(alpha), st.press_radius),
            );
        }
        let px = (list.width - press.width) / 2.0;
        text.draw(list, press, px, press_y, |_| st.press.faded(alpha));

        // The melody, and the marker singing it in the middle.
        let mid = list.width / 2.0;
        let band = st.melody_top + top;
        for bar in bars(self.t, st.melody_speed) {
            let x = mid + bar.x;
            if x > list.width || x + bar.width < 0.0 {
                continue;
            }
            let color = if bar.golden {
                theme.notes.gold
            } else {
                theme.players.colors[bar.index % 4]
            };
            let y = band + self.melody_y(bar.height) - st.melody_bar / 2.0;
            let track = Shape::rounded(st.melody_track, st.melody_radius)
                .with_outline(st.melody_outline, color);
            list.rect(x, y, bar.width, st.melody_bar, &track);
            let filled = bar.width * bar.filled;
            if filled > 0.0 {
                let fill = Shape::rounded(color, st.melody_radius.min(filled / 2.0));
                list.rect(x, y, filled, st.melody_bar, &fill);
            }
        }
        let sparks_at = (mid, band);
        sparkles::draw_at(list, &self.sparkles, &theme.sparkles, sparks_at);
        let marker_y = band + self.melody_y(marker_height(self.t));
        for (i, (size, color)) in st.marker_sizes.iter().zip(&st.marker_colors).enumerate() {
            let glow = if i == 0 { st.marker_glow } else { 0.0 };
            list.marker(
                (mid, marker_y),
                *size,
                MarkerShape::Circle,
                *color,
                glow,
                st.marker_glow_color,
            );
        }

        // "Hold (B) to quit", filling while held.
        let gap = theme.widgets.hint_inner_gap;
        let cap = self.caps.get(Glyph::Action(Action::Back));
        let cap_w = cap.map_or(0.0, |c| widgets::key_cap_width(theme, c) + gap);
        let width = laid.hold.width + gap + cap_w + laid.to_quit.width;
        let quit_y = st.quit_y + top;
        let mut x = (list.width - width) / 2.0;
        let quit_mid = quit_y + laid.hold.height / 2.0;
        text.draw(list, &laid.hold, x, quit_y, |_| st.quit);
        x += laid.hold.width + gap;
        if let Some(cap) = cap {
            widgets::key_cap(list, text, theme, cap, (x, quit_mid, KeyOn::Plain), 1.0);
            x += cap_w;
        }
        text.draw(list, &laid.to_quit, x, quit_y, |_| st.quit);
        if self.quit_progress > 0.0 {
            let line = Shape::rounded(st.quit, 1.0);
            let line_y = quit_y + laid.hold.height + 4.0;
            let start = (list.width - width) / 2.0;
            list.rect(start, line_y, width * self.quit_progress, 2.0, &line);
        }
    }
}

/// The theme's scene, its 1280x720 placed at `origin`. Shapes reaching an
/// edge of the design reach the edge of the screen.
fn draw_scene(list: &mut DrawList, scene: &[SceneShape], (left, top): (f32, f32)) {
    let (width, height) = (list.width, list.height);
    // A coordinate at the design's edge moves out to the screen's.
    let fx = |x: f32| {
        let x = x + left;
        match x - left {
            d if d <= 0.0 => x.min(0.0),
            d if d >= 1280.0 => x.max(width),
            _ => x,
        }
    };
    let fy = |y: f32| {
        let y = y + top;
        match y - top {
            d if d <= 0.0 => y.min(0.0),
            d if d >= 720.0 => y.max(height),
            _ => y,
        }
    };
    for shape in scene {
        match shape {
            SceneShape::Rect { at, color } => {
                let [x, y, w, h] = *at;
                let (x0, y0) = (fx(x), fy(y));
                let (x1, y1) = (fx(x + w), fy(y + h));
                list.rect(x0, y0, x1 - x0, y1 - y0, &Shape::filled(*color));
            }
            SceneShape::Circle { at, color } => {
                let [cx, cy, r] = *at;
                let shape = Shape::rounded(*color, r);
                list.rect(cx + left - r, cy + top - r, 2.0 * r, 2.0 * r, &shape);
            }
            SceneShape::Polygon { points, color } => {
                // A fan from the first point: right for shapes that bulge.
                let p: Vec<(f32, f32)> = points.iter().map(|[x, y]| (x + left, y + top)).collect();
                for pair in p.windows(2).skip(1) {
                    list.triangle([p[0], pair[0], pair[1]], *color);
                }
            }
            SceneShape::Ridge {
                points,
                bottom,
                color,
            } => {
                let bottom = fy(*bottom);
                let mut p: Vec<(f32, f32)> =
                    points.iter().map(|[x, y]| (x + left, y + top)).collect();
                // Level on past the design's edges.
                if let (Some(&first), Some(&last)) = (p.first(), p.last()) {
                    if first.0 > 0.0 {
                        p.insert(0, (0.0, first.1));
                    }
                    if last.0 < width {
                        p.push((width, last.1));
                    }
                }
                for pair in p.windows(2) {
                    list.ridge(pair[0], pair[1], bottom, *color);
                }
            }
            SceneShape::Lines {
                lines,
                width: thick,
                color,
            } => {
                for [x0, y0, x1, y1] in lines {
                    list.segment((x0 + left, y0 + top), (x1 + left, y1 + top), *thick, *color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_scroll_left_and_fill_while_sung() {
        // At 0.4 s the first note (0 to 0.8 s) is half sung and started
        // 0.4 s ago: 48 units left of the marker at 120 per second.
        let all = bars(0.4, 120.0);
        let first = all
            .iter()
            .find(|b| b.index == 0 && b.x.abs() < 100.0)
            .copied();
        let first = first.expect("the first note is near the marker");
        assert!((first.x + 48.0).abs() < 1e-3, "{}", first.x);
        assert!((first.filled - 0.5).abs() < 1e-3);
        assert!((first.width - (0.8 * 120.0 - BAR_GAP)).abs() < 1e-3);
        // The second note hasn't started.
        let second = all
            .iter()
            .find(|b| b.index == 1 && b.x > 0.0 && b.x < 200.0)
            .copied();
        assert_eq!(second.map(|b| b.filled), Some(0.0));
    }

    #[test]
    fn the_marker_holds_a_note_then_glides_to_the_next() {
        assert_eq!(marker_height(0.4), 3.0);
        // Half-way between the first note's end (0.8) and the next (0.95).
        let between = marker_height(0.875);
        assert!(between > 3.0 && between < 5.0, "{between}");
        assert_eq!(marker_height(1.0), 5.0);
        // After the last note it glides back to the first, round the loop.
        let late = marker_height(15.8);
        assert!(late > 1.0 && late < 3.0, "{late}");
        assert_eq!(marker_height(LOOP_S + 0.4), 3.0);
    }

    #[test]
    fn press_start_pulses_gently() {
        let (alpha, grow) = pulse(0.0);
        assert!((alpha - 1.0).abs() < 1e-6 && (grow - 1.018).abs() < 1e-6);
        let (dim, _) = pulse(std::f64::consts::PI / PULSE_RATE);
        assert!((dim - 0.56).abs() < 1e-5);
    }

    #[test]
    fn holding_back_quits_and_letting_go_starts_over() {
        let mut hold = Hold::default();
        hold.press(0.0);
        assert_eq!(hold.progress(0.2), 0.2);
        // The first repeat comes after 350 ms, then every 90 ms.
        hold.press(0.35);
        let mut t = 0.35;
        while t < 1.0 {
            t += 0.09;
            hold.press(t);
        }
        assert_eq!(hold.progress(t), 1.0);
        // A short press, let go: nothing.
        let mut hold = Hold::default();
        hold.press(0.0);
        assert_eq!(hold.progress(0.5), 0.0);
        hold.press(0.6);
        assert!(hold.progress(0.7) < 0.2);
    }

    #[test]
    fn golden_notes_are_found() {
        assert_eq!(golden_at(2.5), Some(3));
        assert_eq!(golden_at(0.5), None);
    }
}
