//! The start screen, SPEC section 8 "Start", design `01`: the theme's
//! scene, the logo and title, a pulsing "Press Start", and a short melody in
//! the player colours that scrolls past and is sung by a marker, with
//! sparkles on its golden notes. Any confirm or start button goes on;
//! holding Back quits.
//!
//! When a song plays behind it (picked at random by the game), the melody
//! is that song's notes, timed by its audio clock, and the logo and "Press
//! Start" pulse to its beat. Without one, the design's tune loops on frame
//! time: decoration, with no sound to keep up with.

use crate::gpu::draw::{DrawList, MarkerShape, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::input::glyphs::{Glyph, Icon, Symbols};
use crate::input::{Action, Press};
use crate::library::thumbs::Picture;
use crate::screens::covers::Covers;
use crate::screens::sparkles::{self, Sparkles};
use crate::store::settings::{Language, SparkleLevel};
use crate::strings;
use std::path::PathBuf;

use crate::theme::{Records, Theme};
use crate::tune::{self, Tune, TuneNote};
use crate::ui::key_caps::KeyCaps;
use crate::ui::motion;
use crate::ui::neon;
use crate::ui::records::{self, Spin};
use crate::ui::widgets::{self, KeyOn};

/// Holding Back this long quits.
pub const HOLD_TO_QUIT_S: f64 = 1.0;
/// How far the arch's bubbles rise, design units (the design's keyframes).
const BUBBLE_RISE: f32 = 520.0;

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

/// The design's tune with a loop on each side, numbered by its notes.
fn looped() -> Vec<(usize, TuneNote)> {
    let mut out = Vec::new();
    for loop_start in [-LOOP_S, 0.0, LOOP_S] {
        for (index, &(start, length, height, golden)) in TUNE.iter().enumerate() {
            let note = TuneNote {
                start_s: start + loop_start,
                length_s: length,
                height,
                golden,
            };
            out.push((index, note));
        }
    }
    out
}

/// The bars of `notes` at time `t`. `speed` is design units per second;
/// positions are relative to the marker. Pure.
pub fn bars_of(notes: &[(usize, TuneNote)], t: f64, speed: f32) -> Vec<Bar> {
    notes
        .iter()
        .map(|&(index, n)| Bar {
            x: ((n.start_s - t) * f64::from(speed)) as f32,
            width: (n.length_s as f32 * speed - BAR_GAP).max(0.0),
            height: n.height,
            filled: ((t - n.start_s) / n.length_s).clamp(0.0, 1.0) as f32,
            index,
            golden: n.golden,
        })
        .collect()
}

/// The design tune's bars at `t` (0 to `LOOP_S`). Pure.
pub fn bars(t: f64, speed: f32) -> Vec<Bar> {
    bars_of(&looped(), t, speed)
}

/// The marker's height in the design's tune at `t`. Pure.
pub fn marker_height(t: f64) -> f32 {
    let notes: Vec<TuneNote> = looped().into_iter().map(|(_, n)| n).collect();
    tune::marker_height(&notes, t.rem_euclid(LOOP_S))
}

/// The golden note being sung at `t`, if any: its number.
fn golden_of(notes: &[(usize, TuneNote)], t: f64) -> Option<usize> {
    notes
        .iter()
        .find(|(_, n)| n.golden && t >= n.start_s && t < n.start_s + n.length_s)
        .map(|(index, _)| *index)
}

/// The golden note just ended at `t` (in the last 0.2 s), if any.
fn golden_ended(notes: &[(usize, TuneNote)], t: f64) -> Option<usize> {
    notes
        .iter()
        .find(|(_, n)| {
            let end = n.start_s + n.length_s;
            n.golden && t >= end && t - end < 0.2
        })
        .map(|(index, _)| *index)
}

/// "Press Start": its opacity and size factor at `beat` seconds. Pure.
pub fn pulse(beat: f64) -> (f32, f32) {
    let wave = (beat * PULSE_RATE).cos() as f32;
    (0.78 + 0.22 * wave, 1.0 + 0.018 * wave)
}

/// "Press Start" on a song's beat, `hit` 1 on the beat to 0. Pure.
pub fn beat_pulse(hit: f32) -> (f32, f32) {
    (0.7 + 0.3 * hit, 1.0 + 0.04 * hit)
}

/// Holding Back: when the press came. Back doesn't repeat, so whether it
/// is still down is asked each frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hold {
    since: Option<f64>,
}

impl Hold {
    /// A Back press at `now`: the hold starts, unless one is going.
    pub fn press(&mut self, now: f64) {
        self.since.get_or_insert(now);
    }

    /// How far to quitting, 0 to 1, at `now`, with Back `down` or not;
    /// letting go starts over.
    pub fn progress(&mut self, now: f64, down: bool) -> f32 {
        if !down {
            self.since = None;
        }
        self.since.map_or(0.0, |start| {
            ((now - start) / HOLD_TO_QUIT_S).clamp(0.0, 1.0) as f32
        })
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
    /// One line, or two ("Karaoke" over "Star").
    title: Vec<TextBlock>,
    press: TextBlock,
    hold: TextBlock,
    to_quit: TextBlock,
    /// "Title – Artist" of the song playing.
    song: Option<TextBlock>,
    /// With records: its title and artist on two lines, at the bottom
    /// right.
    song_title: Option<TextBlock>,
    song_artist: Option<TextBlock>,
}

/// The song now playing behind the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub cover: Option<PathBuf>,
}

/// The record at the bottom (themes with `[records]`): its turn, the cover
/// on its label and the next one fading in over it.
#[derive(Debug, Default)]
struct Turntable {
    spin: Spin,
    /// The label's cover; `None`: the plain label.
    cover: Option<PathBuf>,
    /// The next song's cover fading in, and how far, 0 to 1. It waits
    /// until the cover has loaded (or failed to).
    next: Option<(Option<PathBuf>, f32)>,
    /// The next cover can show: set when drawing, used when updating.
    next_ready: bool,
}

/// The song playing behind the screen.
struct Playing {
    tune: Option<Tune>,
    song: NowPlaying,
    position_s: f64,
    /// The music's beat now, 1 on it falling to 0; `None` until found.
    beat: Option<f32>,
    /// Its audio clock moved since the last frame: music is playing.
    moving: bool,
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
    playing: Option<Playing>,
    turntable: Turntable,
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
            playing: None,
            turntable: Turntable::default(),
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.laid = None;
        self.sparkles.clear();
    }

    /// The song now playing behind the screen, or none.
    pub fn set_song(&mut self, song: Option<NowPlaying>) {
        if self.playing.as_ref().map(|p| &p.song) != song.as_ref() {
            // The record's label fades to the new song's cover.
            let cover = song.as_ref().and_then(|s| s.cover.clone());
            let table = &mut self.turntable;
            if let Some((next, _)) = table.next.take() {
                table.cover = next;
            }
            if table.cover != cover {
                table.next = Some((cover, 0.0));
                table.next_ready = false;
            }
            self.playing = song.map(|song| Playing {
                tune: None,
                song,
                position_s: 0.0,
                beat: None,
                moving: false,
            });
            self.burst = None;
            self.laid = None;
        }
    }

    /// A song plays whose notes haven't been given yet.
    pub fn needs_tune(&self) -> bool {
        self.playing.as_ref().is_some_and(|p| p.tune.is_none())
    }

    /// The playing song's notes, once read.
    pub fn set_tune(&mut self, tune: Tune) {
        if let Some(playing) = &mut self.playing {
            playing.tune = Some(tune);
        }
    }

    /// Where the playing song is (its audio clock, read once a frame),
    /// and how hard its beat hits now (`audio::beats`), if it has one.
    pub fn set_position(&mut self, position_s: f64, beat: Option<f32>) {
        if let Some(playing) = &mut self.playing {
            playing.moving = position_s > playing.position_s;
            playing.position_s = position_s;
            playing.beat = beat;
        }
    }

    /// The notes to show and the time they are shown at: the song's, or
    /// the design's tune.
    fn melody(&self) -> (Vec<(usize, TuneNote)>, f64) {
        match &self.playing {
            Some(Playing {
                tune: Some(tune),
                position_s,
                ..
            }) => {
                // Only what can be on screen, and a little more.
                let near = |n: &TuneNote| (n.start_s - position_s).abs() < 20.0;
                let notes = tune
                    .notes
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, n)| near(n))
                    .collect();
                (notes, *position_s)
            }
            _ => (looped(), self.t),
        }
    }

    /// The song's beat, 1 on it falling to 0; `None` without a song.
    fn beat_hit(&self) -> Option<f32> {
        self.playing.as_ref()?.beat
    }

    /// The sparkles setting.
    pub fn set_sparkles(&mut self, level: crate::store::settings::SparkleLevel) {
        self.sparkles.set_level(level);
    }

    /// `back_down`: a key or button for Back is held now.
    /// A pointer: a click anywhere continues, like A.
    pub fn point(&mut self, _at: (f32, f32)) -> Vec<Action> {
        vec![Action::Confirm]
    }

    pub fn update(&mut self, presses: &[Press], back_down: bool, dt: f64) -> StartNext {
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
        self.quit_progress = self.hold.progress(self.beat, back_down);
        if self.quit_progress >= 1.0 {
            return StartNext::Quit;
        }
        self.sing_sparkles(dt);
        self.turn(dt as f32);
        StartNext::Stay
    }

    /// The record turns while music plays, and stops while the label
    /// changes to the next song's cover.
    fn turn(&mut self, dt: f32) {
        let Some(look) = &self.theme.records else {
            return;
        };
        let table = &mut self.turntable;
        if let Some((next, amount)) = &mut table.next
            && table.next_ready
        {
            *amount += if look.start_fade_s > 0.0 {
                dt / look.start_fade_s
            } else {
                1.0
            };
            if *amount >= 1.0 {
                table.cover = next.take();
                table.next = None;
            }
        }
        let playing = self.playing.as_ref().is_some_and(|p| p.moving);
        let wanted = playing && table.next.is_none() && self.sparkles.level() != SparkleLevel::Off;
        table.spin.update(dt, wanted, look);
    }

    /// Sparkles from the marker on golden notes, and a burst at the end.
    fn sing_sparkles(&mut self, dt: f64) {
        let (notes, t) = self.melody();
        let y = self.melody_y(self.marker(&notes, t));
        let drift = self.speed() * 0.5;
        let sparkle_theme = &self.theme.sparkles;
        if golden_of(&notes, t).is_some() {
            self.sparkles
                .stream(0, 0.0, y, self.beat, drift, sparkle_theme);
        }
        if let Some(index) = golden_ended(&notes, t)
            && self.burst != Some(index)
        {
            self.burst = Some(index);
            self.sparkles.burst(0.0, y, drift, sparkle_theme);
        }
        self.sparkles.update(dt);
    }

    /// How fast the melody scrolls: a real song's short notes go faster,
    /// so they show as bars rather than dots.
    fn speed(&self) -> f32 {
        let st = &self.theme.start;
        if self.playing.as_ref().is_some_and(|p| p.tune.is_some()) {
            st.melody_song_speed
        } else {
            st.melody_speed
        }
    }

    /// The marker's height among `notes` at `t`.
    fn marker(&self, notes: &[(usize, TuneNote)], t: f64) -> f32 {
        if self.playing.as_ref().is_some_and(|p| p.tune.is_some()) {
            let notes: Vec<TuneNote> = notes.iter().map(|(_, n)| *n).collect();
            tune::marker_height(&notes, t)
        } else {
            marker_height(t)
        }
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
        let st = &self.theme.start;
        let title_style = TextStyle::new(st.title_size, st.title_weight);
        text.set_family(self.theme.title_font.as_deref().unwrap_or(&self.theme.font));
        let title = if st.title_two_lines {
            crate::APP_NAME
                .split(' ')
                .map(|line| text.layout(line, title_style))
                .collect()
        } else {
            vec![text.layout(crate::APP_NAME, title_style)]
        };
        text.set_family(&self.theme.font);
        let quit = TextStyle::new(st.quit_size, st.quit_weight);
        self.laid =
            Some(Laid {
                theme: self.theme.name.clone(),
                language: strings::language(),
                title,
                press: text.layout(
                    strings::tr(strings::PRESS_START),
                    TextStyle::new(st.press_size, st.press_weight),
                ),
                hold: text.layout(strings::tr(strings::HOLD), quit),
                to_quit: text.layout(strings::tr(strings::TO_QUIT), quit),
                song: self.playing.as_ref().map(|p| {
                    let words = format!("{} – {}", p.song.title, p.song.artist);
                    text.layout(&words, quit)
                }),
                song_title: self
                    .theme
                    .records
                    .as_ref()
                    .zip(self.playing.as_ref())
                    .map(|(r, p)| {
                        text.layout(
                            &p.song.title,
                            TextStyle::new(r.start_song_size, r.start_song_weight),
                        )
                    }),
                song_artist: self.theme.records.as_ref().zip(self.playing.as_ref()).map(
                    |(r, p)| {
                        text.layout(
                            &p.song.artist,
                            TextStyle::new(r.start_artist_size, r.start_artist_weight),
                        )
                    },
                ),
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
        neon::draw_scene(list, &st.scene, (left, top));
        // Bubbles rise in the arch, with full sparkles only.
        if let Some(color) = st.bubble.0
            && self.sparkles.level() == SparkleLevel::Full
        {
            for &[x, y, rise_s, delay_s, radius] in &st.bubbles {
                let (up, opacity) = neon::bubble_at(self.beat, rise_s, delay_s, BUBBLE_RISE);
                let none = (0.0, color);
                neon::bubble(
                    list,
                    (x + left, y + top - up),
                    radius,
                    color.faded(opacity),
                    none,
                );
            }
        }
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
        let title_w = laid.title.iter().map(|l| l.width).fold(0.0, f32::max);
        let title_h: f32 = laid.title.iter().map(|l| l.height).sum();
        let x = (list.width - logo_w - title_w) / 2.0;
        let title_y = st.title_y + top;
        let hit = self.beat_hit();
        if let Some(slot) = logo {
            // It bounces a little on the song's beat.
            let size = st.logo_size * (1.0 + st.logo_beat * hit.unwrap_or(0.0));
            let lx = x + (st.logo_size - size) / 2.0;
            let y = title_y + (title_h - size) / 2.0;
            list.cover((lx, y, size, size), slot, 0.0, 1.0);
        }
        let title_x = x + logo_w;
        // The title swells on the song's beat too, its glow with it.
        let title_grow = 1.0 + st.title_beat * hit.unwrap_or(0.0);
        let title_centre = (title_x + title_w / 2.0, title_y + title_h / 2.0);
        if let Some(glow) = st.title_glow.0 {
            let radii = (
                (title_w / 2.0) * title_grow + st.title_glow_size,
                (title_h / 2.0) * title_grow + st.title_glow_size,
            );
            neon::soft_glow(list, title_centre, radii, glow);
        }
        let title_mark = list.mark();
        let mut line_y = title_y;
        for line in &laid.title {
            // Each line centred on the widest.
            let lx = title_x + (title_w - line.width) / 2.0;
            for (offset, color) in st.title_shadow_offsets.iter().zip(&st.title_shadows) {
                text.draw(list, line, lx, line_y + offset, |_| *color);
            }
            text.draw(list, line, lx, line_y, |_| st.title);
            line_y += line.height;
        }
        list.grow_text_since(title_mark, title_centre, title_grow);

        // "Press Start", pulsing.
        let (alpha, grow) = hit.map_or_else(|| pulse(self.beat), beat_pulse);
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
                &widgets::glowing(
                    theme,
                    Shape::rounded(fill.faded(alpha), st.press_radius),
                    true,
                    alpha,
                ),
            );
        }
        let px = (list.width - press.width) / 2.0;
        text.draw(list, press, px, press_y, |_| st.press.faded(alpha));

        // The record, behind the melody.
        let records = theme.records.as_ref();
        if let Some(look) = records {
            draw_turntable(list, covers, look, &mut self.turntable, (left, top));
        }
        // The melody, and the marker singing it in the middle.
        let mid = list.width / 2.0;
        let band = st.melody_top + top;
        let (notes, t) = self.melody();
        for bar in bars_of(&notes, t, self.speed()) {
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
        let marker_y = band + self.melody_y(self.marker(&notes, t));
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

        if let (Some(look), Some(title), Some(artist)) =
            (records, &laid.song_title, &laid.song_artist)
        {
            // Title over artist, at the bottom right.
            let right = list.width - look.start_song_right;
            let y = look.start_song_y + top;
            text.draw(list, title, right - title.width, y, |_| st.quit);
            let y = y + title.height;
            text.draw(list, artist, right - artist.width, y, |_| {
                look.start_artist_color
            });
        } else if let Some(song) = &laid.song {
            // A note before the song's name, drawn: the fonts have no ♪.
            let w = &theme.widgets;
            let note_w = w.key_icon_size + w.hint_inner_gap;
            let x = (list.width - song.width - note_w) / 2.0;
            let y = st.song_y + top;
            let centre = (x + w.key_icon_size / 2.0, y + song.height / 2.0);
            widgets::draw_icon(list, theme, Icon::Note, centre, st.quit);
            text.draw(list, song, x + note_w, y, |_| st.quit);
        }

        // "Hold (B) to quit", filling while held.
        let gap = theme.widgets.hint_inner_gap;
        let cap = self.caps.get(Glyph::Action(Action::Back));
        let cap_w = cap.map_or(0.0, |c| widgets::key_cap_width(theme, c) + gap);
        let width = laid.hold.width + gap + cap_w + laid.to_quit.width;
        let quit_y = st.quit_y + top;
        // Centred, or at the bottom left beside the record.
        let quit_x = records.map_or((list.width - width) / 2.0, |r| r.start_quit_left);
        let mut x = quit_x;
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
            list.rect(quit_x, line_y, width * self.quit_progress, 2.0, &line);
        }
    }
}

/// The record at the bottom, with the playing song's cover on its label
/// and the next one fading in over it.
fn draw_turntable(
    list: &mut DrawList,
    covers: &mut Covers,
    look: &Records,
    table: &mut Turntable,
    (left, top): (f32, f32),
) {
    let mut uploads = Vec::new();
    let mut label_of = |cover: &Option<PathBuf>, covers: &mut Covers| match cover {
        Some(path) => records::cover(
            look,
            covers.slot(&Picture::Cover(path.clone()), &mut uploads),
        ),
        None => records::plain(look),
    };
    let label = label_of(&table.cover, covers);
    let at = (
        (left + look.start_x, top + look.start_y),
        look.start_size,
        look.start_label,
    );
    let angle = table.spin.angle;
    records::draw(list, look, at, label, angle, 1.0);
    if let Some((next, amount)) = &table.next {
        let next_label = label_of(next, covers);
        // Ready once its cover has come, or never will.
        table.next_ready = match next {
            Some(path) => {
                next_label.cover.is_some() || covers.is_broken(&Picture::Cover(path.clone()))
            }
            None => true,
        };
        if *amount > 0.0 {
            records::draw_label(list, look, at, next_label, angle, motion::ease_out(*amount));
        }
    }
    list.cover_uploads.extend(uploads);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, cover: &str) -> Option<NowPlaying> {
        Some(NowPlaying {
            title: title.to_owned(),
            artist: "Band".to_owned(),
            cover: Some(PathBuf::from(cover)),
        })
    }

    #[test]
    fn the_record_stops_while_the_label_fades_to_the_next_cover() {
        let mut screen = StartScreen::new(Theme::jukebox());
        screen.set_song(song("One", "/one.png"));
        // The cover hasn't loaded: the label waits, and nothing turns.
        screen.set_position(0.5, None);
        screen.set_position(0.6, None);
        screen.turn(0.3);
        assert!(screen.turntable.next.is_some());
        assert!(!screen.turntable.spin.is_turning());
        // Loaded: it fades in over 0.5 s, then the record turns.
        screen.turntable.next_ready = true;
        screen.turn(0.3);
        assert!(screen.turntable.next.is_some());
        screen.turn(0.3);
        assert_eq!(screen.turntable.cover, Some(PathBuf::from("/one.png")));
        screen.set_position(0.7, None);
        screen.turn(0.1);
        assert!(screen.turntable.spin.is_turning());
        // The next song: the record slows down while its cover comes.
        screen.set_song(song("Two", "/two.png"));
        screen.set_position(0.1, None);
        for _ in 0..5 {
            screen.turn(0.1);
        }
        assert!(!screen.turntable.spin.is_turning());
        // Music that isn't moving doesn't turn it either.
        screen.turntable.next_ready = true;
        screen.turn(0.3);
        screen.turn(0.3);
        assert!(screen.turntable.next.is_none());
        screen.set_position(0.1, None);
        screen.turn(0.1);
        assert!(!screen.turntable.spin.is_turning());
    }

    #[test]
    fn records_dont_turn_with_sparkles_off() {
        let mut screen = StartScreen::new(Theme::jukebox());
        screen.set_sparkles(SparkleLevel::Off);
        screen.set_song(Some(NowPlaying {
            title: "One".to_owned(),
            artist: "Band".to_owned(),
            cover: None,
        }));
        screen.set_position(0.5, None);
        screen.set_position(0.6, None);
        screen.turn(0.2);
        assert!(!screen.turntable.spin.is_turning());
    }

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
        // One press, then held: no repeats come.
        let mut hold = Hold::default();
        hold.press(0.0);
        assert_eq!(hold.progress(0.2, true), 0.2);
        assert_eq!(hold.progress(0.6, true), 0.6);
        assert_eq!(hold.progress(1.0, true), 1.0);
        // A short press, let go: nothing.
        let mut hold = Hold::default();
        hold.press(0.0);
        assert_eq!(hold.progress(0.1, false), 0.0);
        assert_eq!(hold.progress(0.5, false), 0.0);
        // Pressed again: it starts over from then.
        hold.press(0.6);
        assert!(hold.progress(0.7, true) < 0.2);
        // Pressed and let go within one frame: nothing.
        let mut hold = Hold::default();
        hold.press(2.0);
        assert_eq!(hold.progress(2.0, false), 0.0);
        assert_eq!(hold.progress(3.5, true), 0.0);
    }

    #[test]
    fn golden_notes_are_found() {
        assert_eq!(golden_of(&looped(), 2.5), Some(3));
        assert_eq!(golden_of(&looped(), 0.5), None);
        assert_eq!(golden_ended(&looped(), 3.6), Some(3));
    }

    #[test]
    fn the_beat_pulses_press_start() {
        assert_eq!(beat_pulse(1.0), (1.0, 1.04));
        assert_eq!(beat_pulse(0.0), (0.7, 1.0));
    }
}
