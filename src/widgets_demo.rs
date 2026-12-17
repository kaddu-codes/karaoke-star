//! `karaoke-star widgets`: a test screen for milestone 7. It is laid out
//! like the settings (design 08) and uses every shared widget, so it can be
//! tried with each controller: focus moves, held moves repeat, Confirm and
//! Back follow the printed letters, the hint bar shows the symbols of the
//! controller used last. "Last button" shows what each press did.
//!
//! The Theme and Controls rows really work; the others only change.

use anyhow::{Context, Result, anyhow};
use sdl3::event::Event;

use crate::app;
use crate::gpu::draw::{DrawList, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::input::glyphs::{Glyph, PadKind, SymbolSetting};
use crate::input::repeat::Direction;
use crate::input::{Action, Device, Input, Press};
use crate::strings;
use crate::theme::{Rgba, Theme};
use crate::ui::hints::HintBar;
use crate::ui::widgets::{self, ButtonKind};
use crate::ui::{self as ui, Rect, focus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowId {
    Theme,
    Sparkles,
    TextSize,
    Syllables,
    Symbols,
    Swap,
    Delay,
    LastButton,
}

#[derive(Debug, Clone, PartialEq)]
enum Control {
    Choice(Vec<&'static str>, usize),
    Switch(bool),
    /// Value, smallest, largest, step.
    Slider(i32, i32, i32, i32),
    /// Text only; focus skips it.
    Readout,
}

#[derive(Debug, Clone, PartialEq)]
struct Row {
    id: RowId,
    title: &'static str,
    help: &'static str,
    control: Control,
}

fn defaults(section: usize) -> Vec<Row> {
    use strings::*;
    let row = |id, title, help, control| Row {
        id,
        title,
        help,
        control,
    };
    if section == 0 {
        vec![
            row(
                RowId::Theme,
                THEME,
                THEME_HELP,
                Control::Choice(vec![THEME_CLEAN, THEME_ARCADE], 0),
            ),
            row(
                RowId::Sparkles,
                SPARKLES,
                SPARKLES_HELP,
                Control::Choice(vec![SPARKLES_FULL, SPARKLES_SUBTLE, SPARKLES_OFF], 0),
            ),
            row(
                RowId::TextSize,
                TEXT_SIZE,
                TEXT_SIZE_HELP,
                Control::Choice(vec![TEXT_NORMAL, TEXT_LARGE], 0),
            ),
            row(
                RowId::Syllables,
                SYLLABLES,
                SYLLABLES_HELP,
                Control::Switch(false),
            ),
        ]
    } else {
        vec![
            row(
                RowId::Symbols,
                SYMBOLS,
                SYMBOLS_HELP,
                Control::Choice(
                    vec![
                        SYMBOLS_AUTO,
                        SYMBOLS_XBOX,
                        SYMBOLS_PLAYSTATION,
                        SYMBOLS_NINTENDO,
                        SYMBOLS_STEAM,
                        SYMBOLS_WII,
                    ],
                    0,
                ),
            ),
            row(RowId::Swap, SWAP_AB, SWAP_AB_HELP, Control::Switch(false)),
            row(
                RowId::Delay,
                MIC_DELAY,
                MIC_DELAY_HELP,
                Control::Slider(120, 0, 300, 5),
            ),
            row(
                RowId::LastButton,
                LAST_BUTTON,
                LAST_BUTTON_HELP,
                Control::Readout,
            ),
        ]
    }
}

const SECTIONS: [&str; 2] = [strings::SECTION_LOOK, strings::SECTION_CONTROLS];

/// What can have focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Nav(usize),
    Reset,
    Row(usize),
    Close,
}

/// All text, laid out for the current theme and values.
struct Laid {
    title: TextBlock,
    heading: TextBlock,
    nav: Vec<TextBlock>,
    reset: TextBlock,
    close: TextBlock,
    /// Title, help, and the options or value text of each row.
    rows: Vec<(TextBlock, TextBlock, Vec<TextBlock>)>,
}

pub struct WidgetsScreen {
    theme: Theme,
    sections: [Vec<Row>; 2],
    section: usize,
    focus: Target,
    last: String,
    hints: HintBar,
    laid: Option<Laid>,
    /// The last frame's size in design units: focus moves on that layout.
    size: (f32, f32),
}

impl WidgetsScreen {
    pub fn new(theme: Theme) -> WidgetsScreen {
        WidgetsScreen {
            theme,
            sections: [defaults(0), defaults(1)],
            section: 0,
            focus: Target::Nav(0),
            last: strings::NOTHING_YET.to_owned(),
            hints: HintBar::new(&[
                (Glyph::Action(Action::Confirm), strings::HINT_SELECT),
                (Glyph::LeftRight, strings::HINT_ADJUST),
                (Glyph::Action(Action::Back), strings::HINT_CLOSE),
                (Glyph::Tabs, strings::HINT_SECTION),
            ]),
            laid: None,
            size: (1280.0, 720.0),
        }
    }

    fn rows(&self) -> &[Row] {
        &self.sections[self.section]
    }

    fn value(&self, id: RowId) -> Option<&Control> {
        self.sections
            .iter()
            .flatten()
            .find(|r| r.id == id)
            .map(|r| &r.control)
    }

    /// Returns false to close the screen. `device` made the presses.
    pub fn update(&mut self, presses: &[Press], device: &Device) -> bool {
        for press in presses {
            let device = match device {
                Device::Keyboard => strings::KEYBOARD.to_owned(),
                Device::Mouse => strings::MOUSE.to_owned(),
                Device::Pad { name, .. } => name.clone(),
            };
            let held = if press.repeat {
                format!(" ({})", strings::HELD)
            } else {
                String::new()
            };
            self.last = format!("{}{held} · {device}", strings::action_name(press.action));
            if !self.handle(*press) {
                return false;
            }
        }
        // Text changes with the values. Laid out again after all presses:
        // focus moves on the layout as it was drawn.
        if !presses.is_empty() {
            self.laid = None;
        }
        // The settings take effect at once.
        let theme = match self.value(RowId::Theme) {
            Some(Control::Choice(_, 1)) => strings::THEME_ARCADE,
            _ => strings::THEME_CLEAN,
        };
        if self.theme.name != theme {
            self.theme = if theme == strings::THEME_ARCADE {
                Theme::arcade()
            } else {
                Theme::clean()
            };
            self.laid = None;
        }
        true
    }

    /// The Controls section's settings: symbols, and swap A and B.
    pub fn controls(&self) -> (SymbolSetting, bool) {
        let symbols = match self.value(RowId::Symbols) {
            Some(Control::Choice(_, 1)) => SymbolSetting::Fixed(PadKind::Xbox),
            Some(Control::Choice(_, 2)) => SymbolSetting::Fixed(PadKind::PlayStation),
            Some(Control::Choice(_, 3)) => SymbolSetting::Fixed(PadKind::Nintendo),
            Some(Control::Choice(_, 4)) => SymbolSetting::Fixed(PadKind::Steam),
            Some(Control::Choice(_, 5)) => SymbolSetting::Fixed(PadKind::Wii),
            _ => SymbolSetting::Auto,
        };
        let swap = matches!(self.value(RowId::Swap), Some(Control::Switch(true)));
        (symbols, swap)
    }

    fn handle(&mut self, press: Press) -> bool {
        match press.action {
            Action::Back => return false,
            Action::PreviousTab | Action::NextTab => {
                let n = SECTIONS.len();
                let by = if press.action == Action::NextTab {
                    1
                } else {
                    n - 1
                };
                self.show(Some((self.section + by) % n));
            }
            Action::Confirm => match self.focus {
                Target::Nav(_) => {
                    if let Some(i) = self.rows().iter().position(is_focusable) {
                        self.focus = Target::Row(i);
                    }
                }
                Target::Reset => self.sections[self.section] = defaults(self.section),
                Target::Close => return false,
                Target::Row(i) => {
                    let section = self.section;
                    match &mut self.sections[section][i].control {
                        Control::Choice(options, value) => *value = (*value + 1) % options.len(),
                        Control::Switch(on) => *on = !*on,
                        Control::Slider(..) | Control::Readout => {}
                    }
                }
            },
            action => {
                if let Some(direction) = action.direction()
                    && !self.adjust(direction)
                    && !(press.repeat && self.is_adjustable())
                {
                    self.move_focus(direction);
                }
            }
        }
        true
    }

    fn is_adjustable(&self) -> bool {
        matches!(self.focus, Target::Row(i) if self.rows().get(i).is_some_and(is_focusable))
    }

    /// Left and Right change the focused control; false if it can't take
    /// the move (it is at its end, or not a control at all).
    fn adjust(&mut self, direction: Direction) -> bool {
        let Target::Row(i) = self.focus else {
            return false;
        };
        let by = match direction {
            Direction::Left => -1,
            Direction::Right => 1,
            Direction::Up | Direction::Down => return false,
        };
        let section = self.section;
        let Some(row) = self.sections[section].get_mut(i) else {
            return false;
        };
        match &mut row.control {
            Control::Choice(options, value) => {
                let last = options.len() as i32 - 1;
                match ui::step(*value as i32, by, 1, 0, last) {
                    Some(next) => *value = next as usize,
                    None => return false,
                }
            }
            Control::Switch(on) => {
                if *on == (by > 0) {
                    return false;
                }
                *on = by > 0;
            }
            Control::Slider(value, min, max, step) => match ui::step(*value, by, *step, *min, *max)
            {
                Some(next) => *value = next,
                None => return false,
            },
            Control::Readout => return false,
        }
        true
    }

    fn move_focus(&mut self, direction: Direction) {
        // The layout needs a list's size; the last frame's is the one shown.
        let targets = self.targets(self.size.0, self.size.1);
        let rects: Vec<Rect> = targets.iter().map(|(_, r)| *r).collect();
        let Some(from) = targets.iter().position(|(t, _)| *t == self.focus) else {
            self.focus = targets.first().map_or(Target::Nav(0), |(t, _)| *t);
            return;
        };
        if let Some(to) = focus::nearest(&rects, from, direction) {
            self.focus = targets[to].0;
            // Focusing a section in the navigation shows it.
            if let Target::Nav(i) = self.focus {
                self.show(Some(i));
            }
        }
    }

    /// Shows section `i`. Focus in the navigation follows it; focus on a row
    /// that the new section lacks moves to its last row.
    fn show(&mut self, section: Option<usize>) {
        let Some(i) = section else { return };
        self.section = i;
        match self.focus {
            Target::Nav(_) => self.focus = Target::Nav(i),
            Target::Row(r) => {
                let focusable: Vec<usize> = (0..self.rows().len())
                    .filter(|&k| is_focusable(&self.rows()[k]))
                    .collect();
                if !focusable.contains(&r) {
                    self.focus = focusable.last().map_or(Target::Nav(i), |&k| Target::Row(k));
                }
            }
            Target::Reset | Target::Close => {}
        }
    }
}

fn is_focusable(row: &Row) -> bool {
    row.control != Control::Readout
}

// Layout: one function gives every rect, for drawing and for focus.
impl WidgetsScreen {
    fn lay_out(&mut self, text: &mut Text) {
        if self.laid.is_some() {
            return;
        }
        text.set_family(&self.theme.font);
        let w = &self.theme.widgets;
        let style = TextStyle::new;
        let control = style(w.control_size, w.control_weight);
        let rows = self.sections[self.section]
            .iter()
            .map(|row| {
                let parts = match &row.control {
                    Control::Choice(options, _) => {
                        options.iter().map(|o| text.layout(o, control)).collect()
                    }
                    Control::Switch(_) => Vec::new(),
                    Control::Slider(value, ..) => {
                        vec![text.layout(&strings::milliseconds(*value), control)]
                    }
                    Control::Readout => vec![text.layout(&self.last, control)],
                };
                (
                    text.layout(row.title, style(w.row_title_size, w.row_title_weight)),
                    text.layout(row.help, style(w.row_help_size, w.row_help_weight)),
                    parts,
                )
            })
            .collect();
        self.laid = Some(Laid {
            title: text.layout(strings::WIDGETS_TITLE, style(w.title_size, w.title_weight)),
            heading: text.layout(
                SECTIONS[self.section],
                style(w.heading_size, w.heading_weight),
            ),
            nav: SECTIONS
                .iter()
                .map(|s| text.layout(s, style(w.nav_size, w.nav_weight)))
                .collect(),
            reset: text.layout(
                strings::RESET_SECTION,
                widgets::button_style(&self.theme, ButtonKind::Plain),
            ),
            close: text.layout(
                strings::CLOSE,
                widgets::button_style(&self.theme, ButtonKind::Primary),
            ),
            rows,
        });
    }

    /// Every focusable element and where it is, for a list `width` by
    /// `height`. Needs `lay_out` first (button widths depend on text).
    fn targets(&self, width: f32, height: f32) -> Vec<(Target, Rect)> {
        let Some(laid) = &self.laid else {
            return Vec::new();
        };
        let w = &self.theme.widgets;
        let mut out = Vec::new();
        let item_w = w.nav_width - 2.0 * w.nav_padding;
        let mut y = w.nav_top + laid.title.height + w.nav_inset;
        for i in 0..SECTIONS.len() {
            out.push((
                Target::Nav(i),
                Rect::new(w.nav_padding, y, item_w, w.nav_item_height),
            ));
            y += w.nav_item_height + w.nav_item_gap;
        }
        let reset_w = widgets::button_width(&self.theme, &laid.reset, ButtonKind::Plain);
        out.push((
            Target::Reset,
            Rect::new(
                width - w.content_padding - reset_w,
                w.content_top,
                reset_w,
                w.control_height,
            ),
        ));
        for (i, row) in self.rows().iter().enumerate() {
            // The whole row, not its control: controls of different widths
            // sit at different places, rows make one straight column.
            if is_focusable(row) {
                out.push((Target::Row(i), self.row_rect(i, width)));
            }
        }
        let close_w = widgets::button_width(&self.theme, &laid.close, ButtonKind::Primary);
        let bar = height - w.bar_height;
        out.push((
            Target::Close,
            Rect::new(
                width - w.bar_padding - close_w,
                bar + (w.bar_height - w.primary_height) / 2.0,
                close_w,
                w.primary_height,
            ),
        ));
        out
    }

    fn row_rect(&self, i: usize, width: f32) -> Rect {
        let w = &self.theme.widgets;
        let x = w.nav_width + w.content_padding;
        let row_w = w.row_width.min(width - x - w.content_padding);
        Rect::new(x, w.rows_top + i as f32 * w.row_height, row_w, w.row_height)
    }

    fn control_rect(&self, i: usize, width: f32) -> Rect {
        let w = &self.theme.widgets;
        let row = self.row_rect(i, width);
        let (cw, ch) = match (&self.rows()[i].control, &self.laid) {
            (Control::Switch(_), _) => (w.switch_width, w.switch_height),
            (Control::Choice(..), Some(laid)) => {
                let labels: f32 = laid.rows[i].2.iter().map(|l| l.width).sum();
                let n = laid.rows[i].2.len() as f32;
                let needed = labels
                    + n * 2.0 * w.control_padding
                    + 2.0 * w.segment_padding
                    + (n - 1.0) * w.segment_gap;
                (needed.max(w.segment_width), w.control_height)
            }
            _ => (w.segment_width, w.control_height),
        };
        Rect::new(row.x + row.w - cw, row.y + (row.h - ch) / 2.0, cw, ch)
    }

    pub fn draw(&mut self, list: &mut DrawList, text: &mut Text, input: &Input) {
        self.size = (list.width, list.height);
        self.lay_out(text);
        let targets = self.targets(list.width, list.height);
        let rect_of = |t: Target| targets.iter().find(|(k, _)| *k == t).map(|(_, r)| *r);
        let theme = &self.theme;
        let ui = &theme.ui;
        let w = &theme.widgets;
        let Some(laid) = &self.laid else { return };
        let bar = HintBar::top(theme, list);

        list.rect(0.0, 0.0, list.width, list.height, &Shape::filled(ui.ground));
        list.rect(0.0, 0.0, w.nav_width, bar, &Shape::filled(ui.card));
        text.draw(
            list,
            &laid.title,
            w.nav_padding + w.nav_inset,
            w.nav_top,
            |_| ui.text,
        );
        for (i, label) in laid.nav.iter().enumerate() {
            if let Some(rect) = rect_of(Target::Nav(i)) {
                let state = (i == self.section, self.focus == Target::Nav(i));
                widgets::nav_item(list, text, theme, rect, label, state);
            }
        }

        let content_x = w.nav_width + w.content_padding;
        let heading_y = w.content_top + (w.control_height - laid.heading.height) / 2.0;
        text.draw(list, &laid.heading, content_x, heading_y, |_| ui.text);
        if let Some(rect) = rect_of(Target::Reset) {
            let focused = self.focus == Target::Reset;
            widgets::button(
                list,
                text,
                theme,
                rect,
                &laid.reset,
                ButtonKind::Plain,
                focused,
                1.0,
            );
        }

        for (i, row) in self.sections[self.section].iter().enumerate() {
            let (title, help, parts) = &laid.rows[i];
            let rect = self.row_rect(i, list.width);
            widgets::row(list, text, theme, rect, (title, Some(help)));
            let focused = self.focus == Target::Row(i);
            let control = self.control_rect(i, list.width);
            match &row.control {
                Control::Choice(_, value) => {
                    widgets::segmented(list, text, theme, control, parts, (*value, focused));
                }
                Control::Switch(on) => widgets::switch(list, theme, control, *on, focused),
                Control::Slider(value, min, max, _) => {
                    let fraction = (*value - *min) as f32 / (*max - *min).max(1) as f32;
                    if let Some(value_text) = parts.first() {
                        widgets::slider(
                            list,
                            text,
                            theme,
                            control,
                            (fraction, value_text),
                            focused,
                        );
                    }
                }
                Control::Readout => {
                    if let Some(value_text) = parts.first() {
                        let x = rect.x + rect.w - value_text.width;
                        let y = rect.y + (rect.h - value_text.height) / 2.0;
                        text.draw(list, value_text, x, y, |_| ui.text);
                    }
                }
            }
        }

        self.hints.draw(list, text, theme, input.symbols());
        if let Some(rect) = rect_of(Target::Close) {
            let focused = self.focus == Target::Close;
            widgets::button(
                list,
                text,
                theme,
                rect,
                &laid.close,
                ButtonKind::Primary,
                focused,
                1.0,
            );
        }
    }
}

pub fn run() -> Result<()> {
    let theme = Theme::clean();
    let family = theme.font.clone();
    let fonts = std::thread::Builder::new()
        .name("font loader".into())
        .spawn(move || Text::load(&family))
        .context("could not start the font loader")?;
    let mut app = app::open(Some(strings::WIDGETS_TITLE))?;
    app.gpu.clear(&app.window, theme.ui.ground)?;
    let mut input = Input::new(&app.sdl);
    let mut text = fonts
        .join()
        .map_err(|_| anyhow!("the font loader stopped unexpectedly"))?;
    let mut screen = WidgetsScreen::new(theme);
    let mut redraw = true;
    loop {
        let mut events: Vec<Event> = Vec::new();
        if !redraw && !input.is_holding() {
            events.extend(app.events.wait_event_timeout(IDLE_WAIT));
        }
        events.extend(app.events.poll_iter());
        let mut presses = Vec::new();
        for event in &events {
            if matches!(event, Event::Quit { .. }) {
                return Ok(());
            }
            redraw |= app::needs_redraw(event);
            presses.extend(input.handle(event));
        }
        presses.extend(input.repeats());
        redraw |= !presses.is_empty();
        if !screen.update(&presses, input.last_device()) {
            return Ok(());
        }
        (input.symbols, input.swap_confirm) = screen.controls();
        if redraw {
            let (width, height) = app.window.size_in_pixels();
            let mut list = DrawList::new(width, height, Rgba::TRANSPARENT);
            text.begin_frame();
            screen.draw(&mut list, &mut text, &input);
            app.gpu.render(&app.window, &list, text.take_uploads())?;
            redraw = list.is_incomplete();
        }
    }
}

/// Nothing moves on this screen: sleep until something happens.
const IDLE_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

#[cfg(test)]
mod tests {
    use super::*;

    fn press(action: Action) -> Press {
        Press {
            action,
            repeat: false,
        }
    }

    fn held(action: Action) -> Press {
        Press {
            action,
            repeat: true,
        }
    }

    /// A screen laid out at the design size, as after its first frame.
    fn screen(text: &mut Text) -> WidgetsScreen {
        let mut screen = WidgetsScreen::new(Theme::clean());
        screen.lay_out(text);
        screen
    }

    /// Presses one at a time, laying out again between them as frames do.
    fn send(screen: &mut WidgetsScreen, text: &mut Text, presses: &[Press]) -> bool {
        for p in presses {
            if !screen.update(&[*p], &Device::Keyboard) {
                return false;
            }
            screen.lay_out(text);
        }
        true
    }

    fn choice(screen: &WidgetsScreen, id: RowId) -> Option<usize> {
        match screen.value(id) {
            Some(Control::Choice(_, v)) => Some(*v),
            _ => None,
        }
    }

    #[test]
    fn right_from_the_navigation_enters_the_rows_and_changes_them() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        assert_eq!(s.focus, Target::Nav(0));
        send(&mut s, &mut text, &[press(Action::Right)]);
        assert_eq!(s.focus, Target::Row(0));
        send(&mut s, &mut text, &[press(Action::Right)]);
        assert_eq!(choice(&s, RowId::Theme), Some(1));
        assert_eq!(s.theme.name, "Arcade");
        // Held at the end: stays put. Pressed again: focus moves on.
        send(&mut s, &mut text, &[held(Action::Right)]);
        assert_eq!(s.focus, Target::Row(0));
        send(
            &mut s,
            &mut text,
            &[press(Action::Left), press(Action::Left)],
        );
        assert_eq!(choice(&s, RowId::Theme), Some(0));
        assert_eq!(s.focus, Target::Nav(0));
    }

    #[test]
    fn down_walks_the_rows_and_reaches_the_close_button() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        send(&mut s, &mut text, &[press(Action::Right)]);
        for row in 1..4 {
            send(&mut s, &mut text, &[press(Action::Down)]);
            assert_eq!(s.focus, Target::Row(row));
        }
        send(&mut s, &mut text, &[press(Action::Down)]);
        assert_eq!(s.focus, Target::Close);
        assert!(!send(&mut s, &mut text, &[press(Action::Confirm)]));
    }

    #[test]
    fn tabs_switch_sections_and_focus_skips_the_readout() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        send(&mut s, &mut text, &[press(Action::NextTab)]);
        assert_eq!((s.section, s.focus), (1, Target::Nav(1)));
        send(&mut s, &mut text, &[press(Action::Confirm)]);
        assert_eq!(s.focus, Target::Row(0));
        // Down past the slider goes to Close, not the "Last button" text.
        let downs = [press(Action::Down); 3];
        send(&mut s, &mut text, &downs);
        assert_eq!(s.focus, Target::Close);
        send(&mut s, &mut text, &[press(Action::PreviousTab)]);
        assert_eq!(s.section, 0);
    }

    #[test]
    fn the_controls_take_effect_and_reset() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        let go = [
            press(Action::NextTab),
            press(Action::Confirm),
            press(Action::Right),
            press(Action::Right),
            press(Action::Down),
            press(Action::Confirm),
        ];
        send(&mut s, &mut text, &go);
        assert_eq!(
            s.controls(),
            (SymbolSetting::Fixed(PadKind::PlayStation), true)
        );
        // The slider steps while held, and stops at its end.
        send(&mut s, &mut text, &[press(Action::Down)]);
        let mut holding = vec![press(Action::Right)];
        holding.extend([held(Action::Right); 40]);
        send(&mut s, &mut text, &holding);
        assert!(matches!(
            s.value(RowId::Delay),
            Some(Control::Slider(300, ..))
        ));
        assert_eq!(s.focus, Target::Row(2));
        // Up to "Reset section", which puts the section back.
        let up = [press(Action::Up); 3];
        send(&mut s, &mut text, &up);
        assert_eq!(s.focus, Target::Reset);
        send(&mut s, &mut text, &[press(Action::Confirm)]);
        assert_eq!(s.controls(), (SymbolSetting::Auto, false));
    }

    #[test]
    fn back_closes_and_the_last_button_is_shown() {
        let mut text = Text::built_in_only();
        let mut s = screen(&mut text);
        send(&mut s, &mut text, &[press(Action::Search)]);
        assert!(s.last.starts_with("Search"), "{}", s.last);
        assert!(!send(&mut s, &mut text, &[press(Action::Back)]));
    }
}
