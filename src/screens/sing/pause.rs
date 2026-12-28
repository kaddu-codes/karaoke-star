//! The pause menu over the singing screen, design `06` and SPEC section 8,
//! "Pause". Four buttons on the left: Resume, Restart song, Change players,
//! Quit to songs; the last three ask first, with Cancel selected. Beside
//! them, what can be changed mid-song: background, dimming, sparkles, the
//! original singer and this song's lyric timing.
//!
//! The menu only keeps its values and focus; the singing screen applies
//! them (`Outcome::Changed`).

use crate::gpu::draw::{DrawList, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::input::glyphs::{Glyph, Symbols};
use crate::input::repeat::Direction;
use crate::input::{Action, Press};
use crate::store::settings::SparkleLevel;
use crate::strings;
use crate::theme::Theme;
use crate::ui::hints::HintBar;
use crate::ui::motion::{self, Appear};
use crate::ui::widgets;
use crate::ui::{self as ui, Rect, focus};

use super::background::Mode;

/// Lyric timing moves in these steps, up to this far either way.
pub const TIMING_STEP_MS: i32 = 25;
pub const TIMING_MOST_MS: i32 = 2000;
/// The design's dimming slider stops here: darker hides the video.
pub const DIMMING_MOST: i32 = 80;
const VOLUME_STEP: i32 = 5;

/// What the menu can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Values {
    pub background: Mode,
    /// Percent.
    pub dimming: u8,
    pub sparkles: SparkleLevel,
    /// Percent.
    pub original_singer: u8,
    pub lyric_offset_ms: i32,
}

/// The buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Resume,
    Restart,
    ChangePlayers,
    Quit,
}

/// What the menu wants after a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    /// A value changed: apply `PauseMenu::values`.
    Changed,
    Chosen(Choice),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Background,
    Dimming,
    Sparkles,
    Singer,
    Timing,
}

const CONTROLS: [Control; 5] = [
    Control::Background,
    Control::Dimming,
    Control::Sparkles,
    Control::Singer,
    Control::Timing,
];
const BACKGROUNDS: [Mode; 4] = [Mode::Video, Mode::Visualiser, Mode::Picture, Mode::Plain];
const SPARKLES: [SparkleLevel; 3] = [SparkleLevel::Full, SparkleLevel::Subtle, SparkleLevel::Off];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Button(Choice),
    Control(Control),
}

/// "Restart this song?": `yes` has focus once moved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ask {
    choice: Choice,
    yes: bool,
    appear: Appear,
}

/// The text, laid out for the current values.
struct Laid {
    title: TextBlock,
    song: TextBlock,
    time: TextBlock,
    lost: Option<TextBlock>,
    buttons: Vec<TextBlock>,
    labels: Vec<TextBlock>,
    backgrounds: Vec<TextBlock>,
    sparkles: Vec<TextBlock>,
    dimming: TextBlock,
    singer: TextBlock,
    timing: TextBlock,
    ask: Option<(TextBlock, TextBlock, TextBlock, TextBlock)>,
}

pub struct PauseMenu {
    theme: Theme,
    values: Values,
    buttons: Vec<Choice>,
    /// The song has a separate vocals track: "Original singer" works.
    has_vocals: bool,
    /// A song without scores loses nothing on Restart or Quit.
    scoring: bool,
    song: String,
    time: String,
    lost: Option<String>,
    focus: Focus,
    ask: Option<Ask>,
    /// The menu coming in.
    appear: Appear,
    hints: HintBar,
    laid: Option<Laid>,
    /// Values or focus changed since `laid` was made: laid out again
    /// before the next frame, focus moving on the old layout meanwhile.
    stale: bool,
    /// The last frame's width and top offset: focus moves on that layout.
    size: (f32, f32),
    /// Where the question's buttons were drawn, for pointing.
    ask_buttons: [Rect; 2],
}

impl PauseMenu {
    /// `time`: "1:34 of 3:48". `lost`: what was unplugged, if that paused
    /// the song.
    pub fn new(
        theme: Theme,
        values: Values,
        song: &str,
        time: String,
        options: MenuOptions,
    ) -> PauseMenu {
        let mut buttons = vec![Choice::Resume, Choice::Restart];
        if options.can_change_players {
            buttons.push(Choice::ChangePlayers);
        }
        buttons.push(Choice::Quit);
        PauseMenu {
            theme,
            values,
            buttons,
            has_vocals: options.has_vocals,
            scoring: options.scoring,
            song: song.to_owned(),
            time,
            lost: options.lost,
            focus: Focus::Button(Choice::Resume),
            ask: None,
            appear: Appear::starting(),
            hints: HintBar::new(&[
                (Glyph::Action(Action::Confirm), strings::HINT_SELECT),
                (Glyph::LeftRight, strings::HINT_ADJUST),
                (Glyph::Action(Action::Back), strings::HINT_RESUME),
            ]),
            laid: None,
            stale: false,
            size: (1280.0, 0.0),
            ask_buttons: [Rect::default(); 2],
        }
    }

    pub fn values(&self) -> Values {
        self.values
    }

    /// Another thing was lost while the menu is open.
    pub fn set_lost(&mut self, lost: String) {
        self.lost = Some(lost);
        self.stale = true;
    }

    /// A pointer at `at` (SPEC section 11, Pointing): what is under it
    /// takes focus. Returns what a click there presses: on a control, a
    /// step towards the side clicked, or straight to the option.
    pub fn point(&mut self, at: (f32, f32)) -> Vec<Action> {
        if let Some(ask) = &mut self.ask {
            return match point_ask(&self.ask_buttons, at) {
                Some(yes) => {
                    ask.yes = yes;
                    vec![Action::Confirm]
                }
                None => Vec::new(),
            };
        }
        let (width, top) = self.size;
        let targets = self.targets(width, top);
        let Some((focus, rect)) = targets.iter().rev().find(|(_, r)| r.contains(at)).copied()
        else {
            return Vec::new();
        };
        if focus != self.focus {
            self.focus = focus;
            self.stale = true;
        }
        let Some(laid) = &self.laid else {
            return Vec::new();
        };
        let v = &self.values;
        let segments = |labels: &[TextBlock], from: usize| {
            let widths: Vec<f32> = labels.iter().map(|l| l.width).collect();
            widgets::segment_rects(&self.theme, rect, &widths)
                .iter()
                .position(|r| r.contains(at))
                .map(|to| ui::steps_to(from, to))
                .unwrap_or_default()
        };
        match focus {
            Focus::Button(_) => vec![Action::Confirm],
            Focus::Control(Control::Background) => {
                let from = BACKGROUNDS.iter().position(|m| *m == v.background);
                segments(&laid.backgrounds, from.unwrap_or(0))
            }
            Focus::Control(Control::Sparkles) => {
                let from = SPARKLES.iter().position(|m| *m == v.sparkles);
                segments(&laid.sparkles, from.unwrap_or(0))
            }
            Focus::Control(_) => vec![ui::click_side(rect, at.0)],
        }
    }

    pub fn update(&mut self, press: Press) -> Outcome {
        let outcome = self.handle(press);
        // Values, focus or the question changed: lay out again. Only on
        // presses, so it is cheap.
        self.stale = true;
        outcome
    }

    fn handle(&mut self, press: Press) -> Outcome {
        if let Some(ask) = &mut self.ask {
            match press.action {
                Action::Back => self.ask = None,
                Action::Left => ask.yes = false,
                Action::Right => ask.yes = true,
                Action::Confirm => {
                    let ask = *ask;
                    self.ask = None;
                    if ask.yes {
                        return Outcome::Chosen(ask.choice);
                    }
                }
                _ => {}
            }
            return Outcome::Stay;
        }
        match press.action {
            Action::Back | Action::Pause => Outcome::Chosen(Choice::Resume),
            Action::Confirm => match self.focus {
                Focus::Button(Choice::Resume) => Outcome::Chosen(Choice::Resume),
                Focus::Button(choice) => {
                    self.ask = Some(Ask {
                        choice,
                        yes: false,
                        appear: Appear::starting(),
                    });
                    Outcome::Stay
                }
                // Confirm steps a choice on, as in the settings.
                Focus::Control(control) => {
                    if self.step(control, 1) || self.wrap(control) {
                        Outcome::Changed
                    } else {
                        Outcome::Stay
                    }
                }
            },
            action => {
                let Some(direction) = action.direction() else {
                    return Outcome::Stay;
                };
                if let Focus::Control(control) = self.focus {
                    let by = match direction {
                        Direction::Left => -1,
                        Direction::Right => 1,
                        Direction::Up | Direction::Down => 0,
                    };
                    if by != 0 && self.step(control, by) {
                        return Outcome::Changed;
                    }
                    // Held at the end: stays there.
                    if by != 0 && press.repeat {
                        return Outcome::Stay;
                    }
                }
                self.move_focus(direction);
                Outcome::Stay
            }
        }
    }

    /// Moves `control` one step; false at its end.
    fn step(&mut self, control: Control, by: i32) -> bool {
        let v = &mut self.values;
        match control {
            Control::Background => {
                let at = BACKGROUNDS.iter().position(|m| *m == v.background);
                let last = BACKGROUNDS.len() as i32 - 1;
                let next = ui::step(at.unwrap_or(0) as i32, by, 1, 0, last);
                next.map(|i| v.background = BACKGROUNDS[i as usize])
                    .is_some()
            }
            Control::Sparkles => {
                let at = SPARKLES.iter().position(|m| *m == v.sparkles);
                let next = ui::step(at.unwrap_or(0) as i32, by, 1, 0, 2);
                next.map(|i| v.sparkles = SPARKLES[i as usize]).is_some()
            }
            Control::Dimming => {
                let next = ui::step(i32::from(v.dimming), by, VOLUME_STEP, 0, DIMMING_MOST);
                next.map(|d| v.dimming = d as u8).is_some()
            }
            Control::Singer => {
                let next = ui::step(i32::from(v.original_singer), by, VOLUME_STEP, 0, 100);
                next.map(|d| v.original_singer = d as u8).is_some()
            }
            Control::Timing => {
                let most = TIMING_MOST_MS;
                let next = ui::step(v.lyric_offset_ms, by, TIMING_STEP_MS, -most, most);
                next.map(|ms| v.lyric_offset_ms = ms).is_some()
            }
        }
    }

    /// Confirm at the last option goes round to the first.
    fn wrap(&mut self, control: Control) -> bool {
        match control {
            Control::Background => self.values.background = BACKGROUNDS[0],
            Control::Sparkles => self.values.sparkles = SPARKLES[0],
            Control::Dimming | Control::Singer | Control::Timing => return false,
        }
        true
    }

    fn move_focus(&mut self, direction: Direction) {
        let (width, top) = self.size;
        let targets = self.targets(width, top);
        let rects: Vec<Rect> = targets.iter().map(|(_, r)| *r).collect();
        let Some(from) = targets.iter().position(|(t, _)| *t == self.focus) else {
            self.focus = Focus::Button(Choice::Resume);
            return;
        };
        if let Some(to) = focus::nearest(&rects, from, direction) {
            self.focus = targets[to].0;
        }
    }

    fn lay_out(&mut self, text: &mut Text) {
        if self.laid.is_some() && !self.stale {
            return;
        }
        self.stale = false;
        let theme = &self.theme;
        let p = &theme.pause;
        let w = &theme.widgets;
        let sub = TextStyle::new(p.sub_size, p.sub_weight);
        let button = TextStyle::new(p.button_size, p.button_weight);
        let label = TextStyle::new(p.label_size, p.label_weight);
        let control = TextStyle::new(w.control_size, w.control_weight);
        let v = self.values;
        let ask = self.ask.map(|ask| {
            let (title, yes) = match ask.choice {
                Choice::Restart => (
                    strings::tr(strings::ASK_RESTART),
                    strings::tr(strings::RESTART),
                ),
                Choice::ChangePlayers => (
                    strings::tr(strings::ASK_PLAYERS),
                    strings::tr(strings::CHANGE_PLAYERS),
                ),
                Choice::Resume | Choice::Quit => {
                    (strings::tr(strings::ASK_QUIT), strings::tr(strings::QUIT))
                }
            };
            let said = if self.scoring {
                strings::tr(strings::SCORE_LOST)
            } else {
                strings::tr(strings::NO_SCORE_LOST)
            };
            let ask_button = TextStyle::new(p.ask_button_size, p.ask_button_weight);
            (
                text.layout(title, TextStyle::new(p.ask_title_size, p.ask_title_weight)),
                text.layout(said, TextStyle::new(p.ask_text_size, p.sub_weight)),
                text.layout(strings::tr(strings::CANCEL), ask_button),
                text.layout(yes, ask_button),
            )
        });
        self.laid = Some(Laid {
            title: text.layout(
                strings::tr(strings::PAUSED),
                TextStyle::new(p.title_size, p.title_weight),
            ),
            song: text.layout(&self.song, sub),
            time: text.layout(&self.time, sub),
            lost: self.lost.as_deref().map(|l| text.layout(l, sub)),
            buttons: self
                .buttons
                .iter()
                .map(|b| text.layout(button_label(*b), button))
                .collect(),
            labels: [
                strings::tr(strings::BACKGROUND),
                strings::tr(strings::DIMMING),
                strings::tr(strings::SPARKLES),
                strings::tr(strings::ORIGINAL_SINGER),
                strings::tr(strings::LYRIC_TIMING),
            ]
            .iter()
            .map(|l| text.layout(l, label))
            .collect(),
            backgrounds: [
                strings::tr(strings::VIDEO),
                strings::tr(strings::VISUALISER),
                strings::tr(strings::PICTURE),
                strings::tr(strings::PLAIN),
            ]
            .iter()
            .map(|l| text.layout(l, control))
            .collect(),
            sparkles: [
                strings::tr(strings::SPARKLES_FULL),
                strings::tr(strings::SPARKLES_SUBTLE),
                strings::tr(strings::SPARKLES_OFF),
            ]
            .iter()
            .map(|l| text.layout(l, control))
            .collect(),
            dimming: text.layout(&strings::percent(i32::from(v.dimming)), control),
            singer: text.layout(&strings::percent(i32::from(v.original_singer)), control),
            timing: text.layout(&strings::lyric_shift(v.lyric_offset_ms), control),
            ask,
        });
    }

    /// The panel's left edge.
    fn panel_x(&self, width: f32) -> f32 {
        (width - self.theme.pause.width) / 2.0
    }

    /// Where each focusable element is, for a screen `width` wide whose
    /// design area starts at `top`. Needs `lay_out` first.
    fn targets(&self, width: f32, top: f32) -> Vec<(Focus, Rect)> {
        let Some(laid) = &self.laid else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, rect) in self.button_rects(laid, width, top).into_iter().enumerate() {
            out.push((Focus::Button(self.buttons[i]), rect));
        }
        for (control, _, rect) in self.control_rects(laid, width, top) {
            if control == Control::Singer && !self.has_vocals {
                continue;
            }
            out.push((Focus::Control(control), rect));
        }
        out
    }

    fn button_rects(&self, laid: &Laid, width: f32, top: f32) -> Vec<Rect> {
        let p = &self.theme.pause;
        let x = self.panel_x(width) + p.padding_x;
        let mut y = top + p.top + p.padding_y + laid.title.height + p.sub_gap;
        y += laid.song.height + laid.time.height;
        if let Some(lost) = &laid.lost {
            y += lost.height;
        }
        y += p.sub_after;
        let w = p.left_width - 2.0 * p.padding_x;
        (0..self.buttons.len())
            .map(|i| {
                Rect::new(
                    x,
                    y + i as f32 * (p.button_height + p.button_gap),
                    w,
                    p.button_height,
                )
            })
            .collect()
    }

    /// Each control with the y of its label and its own rect.
    fn control_rects(&self, laid: &Laid, width: f32, top: f32) -> Vec<(Control, f32, Rect)> {
        let p = &self.theme.pause;
        let x = self.panel_x(width) + p.left_width + p.padding_x;
        let w = p.width - p.left_width - 2.0 * p.padding_x;
        let mut y = top + p.top + p.padding_y;
        let mut out = Vec::new();
        for (i, control) in CONTROLS.iter().enumerate() {
            let label_y = y;
            y += laid.labels[i].height + p.label_gap;
            let h = match control {
                Control::Dimming | Control::Singer => p.slider_height,
                _ => p.control_height,
            };
            out.push((*control, label_y, Rect::new(x, y, w, h)));
            y += h + p.group_gap;
        }
        out
    }

    /// The panel's height: the taller of its two columns.
    fn panel_height(&self, laid: &Laid, width: f32, top: f32) -> f32 {
        let p = &self.theme.pause;
        let panel_top = top + p.top;
        let buttons = self
            .button_rects(laid, width, top)
            .last()
            .map_or(0.0, |r| r.y + r.h);
        let controls = self
            .control_rects(laid, width, top)
            .last()
            .map_or(0.0, |(_, _, r)| r.y + r.h);
        buttons.max(controls) + p.padding_y - panel_top
    }

    pub fn draw(&mut self, list: &mut DrawList, text: &mut Text, symbols: Symbols) {
        let top = list.top_offset();
        self.size = (list.width, top);
        text.set_family(&self.theme.font);
        self.lay_out(text);
        let Some(laid) = &self.laid else { return };
        let theme = &self.theme;
        let p = &theme.pause;
        let ui = &theme.ui;
        let w = &theme.widgets;

        // The veil fades up while the menu rises into place.
        let veil = p.veil.faded(self.appear.amount(w.motion_in));
        list.rect(0.0, 0.0, list.width, list.height, &Shape::filled(veil));
        let mark = list.mark();
        let x = self.panel_x(list.width);
        let panel_top = top + p.top;
        let height = self.panel_height(laid, list.width, top);
        let radius = ui.card_radius;
        if p.outline > 0.0 {
            let ring = Rect::new(x, panel_top, p.width, height).grown(p.outline);
            list.rect(
                ring.x,
                ring.y,
                ring.w,
                ring.h,
                &Shape::rounded(p.outline_color, radius + p.outline),
            );
        }
        list.rect(
            x,
            panel_top,
            p.width,
            height,
            &Shape::rounded(ui.card, radius),
        );
        // The controls' side: its own colour, square where it meets the
        // buttons' side (drawn twice: rounded, then a square strip over the
        // rounded left corners).
        let side_x = x + p.left_width;
        let side_w = p.width - p.left_width;
        list.rect(
            side_x,
            panel_top,
            side_w,
            height,
            &Shape::rounded(ui.drawer, radius),
        );
        list.rect(side_x, panel_top, radius, height, &Shape::filled(ui.drawer));

        // Left: title, song, buttons.
        let mut y = panel_top + p.padding_y;
        let left_x = x + p.padding_x;
        text.draw(list, &laid.title, left_x, y, |_| ui.text);
        y += laid.title.height + p.sub_gap;
        text.draw(list, &laid.song, left_x, y, |_| ui.text_soft);
        y += laid.song.height;
        text.draw(list, &laid.time, left_x, y, |_| ui.text_soft);
        y += laid.time.height;
        if let Some(lost) = &laid.lost {
            text.draw(list, lost, left_x, y, |_| p.lost);
        }
        let buttons = self.button_rects(laid, list.width, top);
        for (i, rect) in buttons.iter().enumerate() {
            let focused = self.ask.is_none() && self.focus == Focus::Button(self.buttons[i]);
            let (fill, ink) = if focused {
                (ui.accent, ui.accent_text)
            } else {
                (ui.chip, ui.text)
            };
            list.rect(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                &Shape::rounded(fill, p.button_radius),
            );
            let label = &laid.buttons[i];
            let ly = rect.y + (rect.h - label.height) / 2.0;
            text.draw(list, label, rect.x + p.button_inset, ly, |_| ink);
        }

        // Right: the controls.
        for (i, (control, label_y, rect)) in self
            .control_rects(laid, list.width, top)
            .into_iter()
            .enumerate()
        {
            let off = control == Control::Singer && !self.has_vocals;
            let ink = if off { ui.text_off } else { ui.text };
            text.draw(list, &laid.labels[i], rect.x, label_y, |_| ink);
            let focused = self.ask.is_none() && self.focus == Focus::Control(control);
            let v = self.values;
            match control {
                Control::Background => {
                    let at = BACKGROUNDS
                        .iter()
                        .position(|m| *m == v.background)
                        .unwrap_or(0);
                    widgets::segmented(list, text, theme, rect, &laid.backgrounds, (at, focused));
                }
                Control::Sparkles => {
                    let at = SPARKLES.iter().position(|m| *m == v.sparkles).unwrap_or(0);
                    widgets::segmented(list, text, theme, rect, &laid.sparkles, (at, focused));
                }
                Control::Dimming => {
                    let fraction = f32::from(v.dimming) / DIMMING_MOST as f32;
                    widgets::slider(list, text, theme, rect, (fraction, &laid.dimming), focused);
                }
                Control::Singer if off => {
                    // No separate vocals: greyed out, nothing to move.
                    let track = Rect::new(rect.x, rect.y, rect.w, rect.h);
                    let y = track.y + (track.h - w.slider_track) / 2.0;
                    let shape = Shape::rounded(ui.well, w.slider_track / 2.0);
                    list.rect(track.x, y, track.w - w.value_width, w.slider_track, &shape);
                }
                Control::Singer => {
                    let fraction = f32::from(v.original_singer) / 100.0;
                    widgets::slider(list, text, theme, rect, (fraction, &laid.singer), focused);
                }
                Control::Timing => self.draw_stepper(list, text, rect, &laid.timing, focused),
            }
        }

        let mid = list.height - p.hints_bottom - w.key_height / 2.0;
        self.hints
            .draw_centred(list, text, theme, symbols, (list.width / 2.0, mid));
        motion::come_in(list, mark, &self.appear, theme);
        if let Some((title, said, cancel, yes)) = &laid.ask {
            let ask = self.ask.unwrap_or(Ask {
                choice: Choice::Quit,
                yes: false,
                appear: Appear::default(),
            });
            let blocks = (title, said, cancel, yes);
            let buttons = draw_ask(&self.theme, list, text, blocks, (ask.yes, &ask.appear));
            self.ask_buttons = buttons;
        }
    }

    /// Minus, the value, plus: Left and Right move it.
    fn draw_stepper(
        &self,
        list: &mut DrawList,
        text: &mut Text,
        rect: Rect,
        value: &TextBlock,
        focused: bool,
    ) {
        let theme = &self.theme;
        let p = &theme.pause;
        let ui = &theme.ui;
        let w = &theme.widgets;
        if focused {
            widgets::focus_ring(list, theme, rect, w.control_radius, 1.0);
        }
        let well = Shape::rounded(ui.well, w.control_radius);
        list.rect(rect.x, rect.y, rect.w, rect.h, &well);
        let pad = w.segment_padding;
        let button_h = rect.h - 2.0 * pad;
        let chip = Shape::rounded(ui.chip, w.segment_radius);
        for (i, bx) in [rect.x + pad, rect.x + rect.w - pad - p.stepper_width]
            .into_iter()
            .enumerate()
        {
            list.rect(bx, rect.y + pad, p.stepper_width, button_h, &chip);
            let (cx, cy) = (bx + p.stepper_width / 2.0, rect.y + rect.h / 2.0);
            let half = p.stepper_symbol / 2.0;
            let stroke = p.stepper_stroke;
            let bar = Shape::rounded(ui.text, stroke / 2.0);
            list.rect(cx - half, cy - stroke / 2.0, p.stepper_symbol, stroke, &bar);
            if i == 1 {
                list.rect(cx - stroke / 2.0, cy - half, stroke, p.stepper_symbol, &bar);
            }
        }
        widgets::centred(list, text, value, rect, ui.text);
    }
}

/// A question with two buttons, Cancel and Yes, over a veil: used by the
/// pause menu and the settings (delete a profile).
pub fn draw_ask(
    theme: &Theme,
    list: &mut DrawList,
    text: &mut Text,
    (title, said, cancel, yes): (&TextBlock, &TextBlock, &TextBlock, &TextBlock),
    (yes_focused, appear): (bool, &Appear),
) -> [Rect; 2] {
    let p = &theme.pause;
    let ui = &theme.ui;
    let top = list.top_offset();
    // A second veil: the menu steps back behind the question, which rises
    // into place.
    let veil = p.veil.faded(appear.amount(theme.widgets.motion_in));
    list.rect(0.0, 0.0, list.width, list.height, &Shape::filled(veil));
    let mark = list.mark();
    let x = (list.width - p.ask_width) / 2.0;
    let y = top + p.ask_top;
    let inner = p.ask_width - 2.0 * p.ask_padding;
    let height = 2.0 * p.ask_padding
        + title.height
        + p.ask_text_gap
        + said.height
        + p.ask_buttons_gap * 2.0
        + p.ask_button_height;
    if p.outline > 0.0 {
        let ring = Rect::new(x, y, p.ask_width, height).grown(p.outline);
        let shape = Shape::rounded(p.outline_color, ui.card_radius + p.outline);
        list.rect(ring.x, ring.y, ring.w, ring.h, &shape);
    }
    let card = Shape::rounded(ui.card, ui.card_radius);
    list.rect(x, y, p.ask_width, height, &card);
    let mut ty = y + p.ask_padding;
    text.draw(
        list,
        title,
        x + (p.ask_width - title.width) / 2.0,
        ty,
        |_| ui.text,
    );
    ty += title.height + p.ask_text_gap;
    text.draw(list, said, x + (p.ask_width - said.width) / 2.0, ty, |_| {
        ui.text_soft
    });
    ty += said.height + p.ask_buttons_gap * 2.0;
    let bw = (inner - p.ask_buttons_gap) / 2.0;
    let mut buttons = [Rect::default(); 2];
    for (i, label) in [cancel, yes].into_iter().enumerate() {
        let focused = (i == 1) == yes_focused;
        let (fill, ink) = if focused {
            (ui.accent, ui.accent_text)
        } else {
            (ui.chip, ui.text)
        };
        let bx = x + p.ask_padding + i as f32 * (bw + p.ask_buttons_gap);
        let rect = Rect::new(bx, ty, bw, p.ask_button_height);
        buttons[i] = rect;
        list.rect(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            &Shape::rounded(fill, p.button_radius),
        );
        widgets::centred(list, text, label, rect, ink);
    }
    motion::come_in(list, mark, appear, theme);
    buttons
}

/// A pointer at `at` over a question's buttons, as `draw_ask` returned
/// them: whether it is on Yes, and what a click presses. Pure.
pub fn point_ask(buttons: &[Rect; 2], at: (f32, f32)) -> Option<bool> {
    buttons.iter().position(|r| r.contains(at)).map(|i| i == 1)
}

/// The options that decide which buttons and controls the menu has.
#[derive(Debug, Clone, Default)]
pub struct MenuOptions {
    pub can_change_players: bool,
    pub has_vocals: bool,
    pub scoring: bool,
    pub lost: Option<String>,
}

fn button_label(choice: Choice) -> &'static str {
    match choice {
        Choice::Resume => strings::tr(strings::RESUME),
        Choice::Restart => strings::tr(strings::RESTART_SONG),
        Choice::ChangePlayers => strings::tr(strings::CHANGE_PLAYERS),
        Choice::Quit => strings::tr(strings::QUIT_TO_SONGS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(action: Action) -> Press {
        Press {
            action,
            repeat: false,
        }
    }

    fn values() -> Values {
        Values {
            background: Mode::Video,
            dimming: 50,
            sparkles: SparkleLevel::Full,
            original_singer: 30,
            lyric_offset_ms: 0,
        }
    }

    fn menu(text: &mut Text, has_vocals: bool) -> PauseMenu {
        let options = MenuOptions {
            can_change_players: true,
            has_vocals,
            scoring: true,
            lost: None,
        };
        let mut menu = PauseMenu::new(
            Theme::clean(),
            values(),
            "Song",
            "0:10 of 3:00".to_owned(),
            options,
        );
        menu.lay_out(text);
        menu
    }

    /// Presses in one frame, as a held stick gives them: no layout between.
    fn send(menu: &mut PauseMenu, presses: &[Press]) -> Outcome {
        let mut last = Outcome::Stay;
        for p in presses {
            last = menu.update(*p);
            if let Outcome::Chosen(_) = last {
                break;
            }
        }
        last
    }

    #[test]
    fn back_resumes_and_the_others_ask_first_with_cancel_selected() {
        let mut text = Text::built_in_only();
        let mut m = menu(&mut text, true);
        assert_eq!(
            send(&mut m, &[press(Action::Back)]),
            Outcome::Chosen(Choice::Resume)
        );
        // Down to "Quit to songs", in one frame.
        let down = [press(Action::Down); 3];
        send(&mut m, &down);
        assert_eq!(m.focus, Focus::Button(Choice::Quit));
        assert_eq!(send(&mut m, &[press(Action::Confirm)]), Outcome::Stay);
        // Cancel is selected: Confirm goes back to the menu.
        assert_eq!(send(&mut m, &[press(Action::Confirm)]), Outcome::Stay);
        assert!(m.ask.is_none());
        let quit = [
            press(Action::Confirm),
            press(Action::Right),
            press(Action::Confirm),
        ];
        assert_eq!(send(&mut m, &quit), Outcome::Chosen(Choice::Quit));
    }

    #[test]
    fn the_controls_change_their_values() {
        let mut text = Text::built_in_only();
        let mut m = menu(&mut text, true);
        // Right from Resume reaches the nearest control; up is the
        // background, which Right changes.
        send(&mut m, &[press(Action::Right)]);
        assert_eq!(m.focus, Focus::Control(Control::Dimming));
        send(&mut m, &[press(Action::Up)]);
        assert_eq!(m.focus, Focus::Control(Control::Background));
        assert_eq!(send(&mut m, &[press(Action::Right)]), Outcome::Changed);
        assert_eq!(m.values().background, Mode::Visualiser);
        m.lay_out(&mut text);
        // Down to the lyric timing: 25 ms steps either way.
        send(&mut m, &[press(Action::Down); 4]);
        assert_eq!(m.focus, Focus::Control(Control::Timing));
        send(&mut m, &[press(Action::Left), press(Action::Left)]);
        assert_eq!(m.values().lyric_offset_ms, -50);
        send(&mut m, &[press(Action::Right)]);
        assert_eq!(m.values().lyric_offset_ms, -25);
    }

    #[test]
    fn without_vocals_focus_skips_the_original_singer() {
        let mut text = Text::built_in_only();
        let mut m = menu(&mut text, false);
        send(&mut m, &[press(Action::Right)]);
        send(&mut m, &[press(Action::Down); 2]);
        assert_eq!(m.focus, Focus::Control(Control::Timing));
    }
}
