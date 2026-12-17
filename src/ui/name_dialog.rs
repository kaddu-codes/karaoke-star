//! The dialog for typing a name with a controller: an on-screen keyboard
//! (design `04`). Used for new singers on the players screen and for
//! renaming and new profiles in the settings.
//!
//! On a controller A types the focused key, B deletes (or cancels when the
//! name is empty), X adds a space and Menu is done. On a real keyboard the
//! letters are typed, Enter is done and Escape cancels.

use crate::gpu::draw::{DrawList, Shape};
use crate::gpu::text::{Text, TextStyle};
use crate::input::Action;
use crate::input::glyphs::{self, Glyph, Symbols};
use crate::sound::{self, Cue};
use crate::store::records::NameProblem;
use crate::strings;
use crate::theme::Theme;
use crate::ui::motion::{self, Appear};
use crate::ui::text_cache::TextCache;
use crate::ui::widgets::{self, KeyOn};
use crate::ui::{Rect, focus};

/// Names are at most this long.
pub const MAX_NAME: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Letter(char),
    Space,
    Delete,
    Done,
}

/// The keys: (key, row, column, columns wide). Ten columns, five rows.
fn keys() -> Vec<(Key, usize, usize, usize)> {
    let mut out = Vec::new();
    for (row, letters) in ["ABCDEFGHIJ", "KLMNOPQRST", "UVWXYZÄÖÜß", "1234567890"]
        .iter()
        .enumerate()
    {
        for (col, c) in letters.chars().enumerate() {
            out.push((Key::Letter(c), row, col, 1));
        }
    }
    out.push((Key::Letter('-'), 4, 0, 1));
    out.push((Key::Letter('.'), 4, 1, 1));
    out.push((Key::Space, 4, 2, 3));
    out.push((Key::Delete, 4, 5, 2));
    out.push((Key::Done, 4, 7, 3));
    out
}

/// What the dialog wants after a press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogEvent {
    Stay,
    Cancel,
    /// The name typed: the caller checks it, and calls `set_problem` if it
    /// won't do.
    Done(String),
}

pub struct NameDialog {
    title: String,
    help: String,
    pub name: String,
    /// Index into `keys()`.
    key: usize,
    problem: Option<NameProblem>,
    cache: TextCache,
    /// The buttons shown on Space, Delete and Done.
    caps: TextCache,
    appear: Appear,
}

impl NameDialog {
    pub fn new(title: &str, help: &str, name: &str) -> NameDialog {
        NameDialog {
            title: title.to_owned(),
            help: help.to_owned(),
            name: name.to_owned(),
            key: 0,
            problem: None,
            cache: TextCache::default(),
            caps: TextCache::default(),
            appear: Appear::starting(),
        }
    }

    pub fn problem(&self) -> Option<NameProblem> {
        self.problem
    }

    pub fn set_problem(&mut self, problem: NameProblem) {
        self.problem = Some(problem);
        sound::cue(Cue::Cant);
    }

    /// Text from a real keyboard.
    pub fn typed(&mut self, typed: &str) {
        for c in typed.chars().filter(|c| !c.is_control()) {
            self.type_char(c, false);
        }
    }

    fn type_char(&mut self, c: char, on_screen: bool) {
        if self.name.chars().count() >= MAX_NAME {
            return;
        }
        if c == ' ' && (self.name.is_empty() || self.name.ends_with(' ')) {
            return;
        }
        // The on-screen keys are capitals: a name starts with one, and
        // each word after a space or a dash.
        let c = if on_screen && !(self.name.is_empty() || self.name.ends_with([' ', '-'])) {
            c.to_lowercase().next().unwrap_or(c)
        } else {
            c
        };
        self.name.push(c);
        self.problem = None;
    }

    fn erase(&mut self) {
        self.name.pop();
        self.problem = None;
    }

    /// `area`: the width and height the dialog is centred in.
    pub fn handle(
        &mut self,
        action: Action,
        from_keyboard: bool,
        theme: &Theme,
        area: (f32, f32),
    ) -> DialogEvent {
        let done = DialogEvent::Done(self.name.trim().to_owned());
        match action {
            // On a real keyboard, Enter is done and Escape cancels; the
            // keys are for controllers.
            Action::Confirm if from_keyboard => return done,
            Action::Back if from_keyboard => return DialogEvent::Cancel,
            Action::Confirm => match keys().get(self.key).map(|k| k.0) {
                Some(Key::Letter(c)) => self.type_char(c, true),
                Some(Key::Space) => self.type_char(' ', true),
                Some(Key::Delete) => self.erase(),
                Some(Key::Done) => return done,
                None => {}
            },
            Action::Back if self.name.is_empty() => return DialogEvent::Cancel,
            Action::Back | Action::Erase => self.erase(),
            Action::Search => self.type_char(' ', true),
            Action::Pause => return done,
            action => {
                let rects = key_rects(theme, area);
                if let Some(direction) = action.direction()
                    && let Some(to) = focus::nearest(&rects, self.key, direction)
                {
                    self.key = to;
                }
            }
        }
        DialogEvent::Stay
    }

    /// A pointer at `at`: the key under it takes focus. Returns what a
    /// click there presses.
    pub fn point(&mut self, at: (f32, f32), theme: &Theme, area: (f32, f32)) -> Vec<Action> {
        match key_rects(theme, area).iter().position(|r| r.contains(at)) {
            Some(key) => {
                self.key = key;
                vec![Action::Confirm]
            }
            None => Vec::new(),
        }
    }

    /// Dims everything above `area`'s bottom and draws the dialog there.
    /// The keys that have a button of their own show it, in `symbols`.
    pub fn draw(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        theme: &Theme,
        symbols: Symbols,
        area: (f32, f32),
    ) {
        let keys = keys();
        let rects = key_rects(theme, area);
        let d = dialog_rect(theme, area);
        let l = &theme.lineup;
        let s = &theme.songs;
        let ui = &theme.ui;
        // The dim fades up while the dialog rises into place.
        let dim = l.dim.faded(self.appear.amount(theme.widgets.motion_in));
        list.rect(0.0, 0.0, list.width, area.1, &Shape::filled(dim));
        let mark = list.mark();
        list.rect(d.x, d.y, d.w, d.h, &Shape::rounded(ui.card, ui.card_radius));
        let x = d.x + l.dialog_padding;
        let mut y = d.y + l.dialog_padding;
        let title = self.cache.get(
            text,
            &self.title,
            TextStyle::new(l.dialog_title_size, l.title_weight),
        );
        text.draw(list, title, x, y, |_| ui.text);
        y += (l.dialog_title_size * 1.3).ceil();
        let (help, ink) = match self.problem {
            Some(NameProblem::Taken) => (strings::tr(strings::NAME_TAKEN), l.problem),
            _ => (self.help.as_str(), ui.text_soft),
        };
        let block = self.cache.get(
            text,
            help,
            TextStyle::new(l.dialog_help_size, l.note_weight),
        );
        text.draw(list, block, x, y, |_| ink);
        y += (l.dialog_help_size * 1.4).ceil() + l.field_gap;

        let field = Rect::new(x, y, d.w - 2.0 * l.dialog_padding, l.field_height);
        list.rect(
            field.x,
            field.y,
            field.w,
            field.h,
            &Shape::rounded(l.fill, l.arrow_radius),
        );
        let mid = field.y + field.h / 2.0;
        let mut caret_x = field.x + l.row_padding;
        if !self.name.is_empty() {
            let block = self.cache.get(
                text,
                &self.name,
                TextStyle::new(l.field_size, l.name_weight),
            );
            text.draw(list, block, caret_x, mid - block.height / 2.0, |_| ui.text);
            caret_x += block.width + l.caret_width;
        }
        let caret_h = l.field_size * 1.1;
        list.rect(
            caret_x,
            mid - caret_h / 2.0,
            l.caret_width,
            caret_h,
            &Shape::filled(ui.text),
        );

        for (i, ((key, ..), rect)) in keys.iter().zip(&rects).enumerate() {
            if i == self.key {
                widgets::focus_ring(list, theme, *rect, s.key_radius, 1.0);
            }
            // Done is the way out, so it stands out.
            let (fill, ink) = match key {
                Key::Done => (ui.accent, ui.accent_text),
                _ => (s.key_fill, ui.text),
            };
            list.rect(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                &Shape::rounded(fill, s.key_radius),
            );
            let (label, size, button) = match key {
                Key::Letter(c) => (c.to_string(), s.key_size, None),
                Key::Space => (
                    strings::tr(strings::SPACE).to_owned(),
                    s.key_wide_size,
                    Some(Action::Search),
                ),
                Key::Delete => (
                    strings::tr(strings::DELETE).to_owned(),
                    s.key_wide_size,
                    Some(Action::Back),
                ),
                Key::Done => (
                    strings::tr(strings::DONE).to_owned(),
                    s.key_wide_size,
                    Some(Action::Pause),
                ),
            };
            let block = self
                .cache
                .get(text, &label, TextStyle::new(size, s.key_weight));
            let Some(action) = button else {
                widgets::centred(list, text, block, *rect, ink);
                continue;
            };
            // The label with its button before it, centred together.
            let glyph = glyphs::glyph(Glyph::Action(action), symbols);
            let cap = self.caps.get(text, glyph, widgets::key_style(theme));
            let gap = theme.widgets.hint_inner_gap;
            let cap_w = widgets::key_cap_width(theme, cap);
            let both = cap_w + gap + block.width;
            let mid = rect.y + rect.h / 2.0;
            if both + 2.0 * gap <= rect.w {
                let x = rect.x + (rect.w - both) / 2.0;
                let on = match key {
                    Key::Done => KeyOn::Accent,
                    _ => KeyOn::Plain,
                };
                widgets::key_cap(list, text, theme, cap, (x, mid, on), 1.0);
                text.draw(
                    list,
                    block,
                    x + cap_w + gap,
                    mid - block.height / 2.0,
                    |_| ink,
                );
            } else {
                widgets::centred(list, text, block, *rect, ink);
            }
        }
        motion::come_in(list, mark, &self.appear, theme);
    }
}

fn dialog_rect(theme: &Theme, (width, height): (f32, f32)) -> Rect {
    let l = &theme.lineup;
    let s = &theme.songs;
    let keys_h = 5.0 * s.key_height + 4.0 * s.key_gap;
    let h = 2.0 * l.dialog_padding
        + (l.dialog_title_size * 1.3).ceil()
        + (l.dialog_help_size * 1.4).ceil()
        + l.field_gap
        + l.field_height
        + l.field_gap
        + keys_h;
    let w = l.dialog_width.min(width - 2.0 * l.padding);
    Rect::new((width - w) / 2.0, (height - h) / 2.0, w, h)
}

fn key_rects(theme: &Theme, area: (f32, f32)) -> Vec<Rect> {
    let l = &theme.lineup;
    let s = &theme.songs;
    let d = dialog_rect(theme, area);
    let columns = l.keyboard_columns.max(1) as f32;
    let inner = d.w - 2.0 * l.dialog_padding;
    let key_w = (inner - s.key_gap * (columns - 1.0)) / columns;
    let top = d.y + d.h - l.dialog_padding - (5.0 * s.key_height + 4.0 * s.key_gap);
    keys()
        .into_iter()
        .map(|(_, row, col, span)| {
            Rect::new(
                d.x + l.dialog_padding + col as f32 * (key_w + s.key_gap),
                top + row as f32 * (s.key_height + s.key_gap),
                span as f32 * key_w + (span as f32 - 1.0) * s.key_gap,
                s.key_height,
            )
        })
        .collect()
}

/// For tests: presses that type `name` on the on-screen keys.
#[cfg(test)]
pub fn presses_for(
    dialog: &NameDialog,
    name: &str,
    theme: &Theme,
    area: (f32, f32),
) -> Vec<Action> {
    let rects = key_rects(theme, area);
    let all = keys();
    let mut at = dialog.key;
    let mut out = Vec::new();
    for c in name
        .chars()
        .map(|c| c.to_uppercase().next().filter(|_| c != 'ß').unwrap_or(c))
    {
        let want = all
            .iter()
            .position(|(k, ..)| match k {
                Key::Letter(l) => *l == c,
                Key::Space => c == ' ',
                _ => false,
            })
            .unwrap_or(0);
        // Walk there one step at a time, as a controller would.
        while at != want {
            let (wx, wy) = rects[want].centre();
            let (ax, ay) = rects[at].centre();
            let action = if (wy - ay).abs() > 1.0 {
                if wy > ay { Action::Down } else { Action::Up }
            } else if wx > ax {
                Action::Right
            } else {
                Action::Left
            };
            let direction = action.direction();
            match direction.and_then(|d| focus::nearest(&rects, at, d)) {
                Some(to) => at = to,
                None => break,
            }
            out.push(action);
        }
        out.push(Action::Confirm);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_on_the_keys_capitalises_words_and_done_hands_the_name_back() {
        let theme = Theme::clean();
        let area = (1280.0, 620.0);
        let mut d = NameDialog::new("New singer", "", "");
        for action in presses_for(&d, "ab c", &theme, area) {
            d.handle(action, false, &theme, area);
        }
        assert_eq!(d.name, "Ab C");
        assert_eq!(
            d.handle(Action::Pause, false, &theme, area),
            DialogEvent::Done("Ab C".to_owned())
        );
        // B deletes, and cancels once the name is empty.
        let mut d = NameDialog::new("Rename", "", "Jo");
        d.handle(Action::Back, false, &theme, area);
        d.handle(Action::Back, false, &theme, area);
        assert_eq!(d.name, "");
        assert_eq!(
            d.handle(Action::Back, false, &theme, area),
            DialogEvent::Cancel
        );
        // The German letters are on the keys, small inside a word.
        let mut d = NameDialog::new("New singer", "", "");
        for action in presses_for(&d, "Jörg Weiß", &theme, area) {
            d.handle(action, false, &theme, area);
        }
        assert_eq!(d.name, "Jörg Weiß");
        // A real keyboard types; Enter is done.
        let mut d = NameDialog::new("Rename", "", "");
        d.typed("Lena");
        assert_eq!(
            d.handle(Action::Confirm, true, &theme, area),
            DialogEvent::Done("Lena".to_owned())
        );
    }
}
