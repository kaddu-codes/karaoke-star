//! The hint bar along the bottom: which buttons do what, in the symbols of
//! the controller used last (SPEC section 11).

use crate::gpu::draw::{DrawList, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::input::glyphs::{self, Glyph, Symbols};
use crate::store::settings::Language;
use crate::strings;
use crate::theme::Theme;

pub struct HintBar {
    items: Vec<(Glyph, String)>,
    laid: Option<Laid>,
}

/// The key caps and words, laid out for these symbols, this theme (by
/// name) and this language; laid out again when one changes.
struct Laid {
    symbols: Symbols,
    theme: String,
    language: Language,
    hints: Vec<(TextBlock, TextBlock)>,
}

impl HintBar {
    pub fn new(items: &[(Glyph, &str)]) -> HintBar {
        HintBar {
            items: items.iter().map(|(g, s)| (*g, (*s).to_owned())).collect(),
            laid: None,
        }
    }

    /// Where the bar starts: a screen's content ends here.
    pub fn top(theme: &Theme, list: &DrawList) -> f32 {
        list.height - theme.widgets.bar_height
    }

    /// Draws the bar and its hints from the left. A primary button on the
    /// right is the screen's own, drawn on top.
    pub fn draw(&mut self, list: &mut DrawList, text: &mut Text, theme: &Theme, symbols: Symbols) {
        let ui = &theme.ui;
        let w = &theme.widgets;
        let top = HintBar::top(theme, list);
        list.rect(0.0, top, list.width, w.bar_height, &Shape::filled(ui.bar));
        if let Some(line) = ui.bar_top_line.0 {
            list.rect(0.0, top, list.width, w.bar_line, &Shape::filled(line));
        }
        self.draw_row(
            list,
            text,
            theme,
            symbols,
            (w.bar_padding, top + w.bar_height / 2.0),
        );
    }

    /// Only the hints, in a row from `x`, centred on `mid`: for screens
    /// whose footer holds more than the hint bar.
    pub fn draw_row(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        theme: &Theme,
        symbols: Symbols,
        (x, mid): (f32, f32),
    ) {
        self.lay_out(text, theme, symbols);
        let ui = &theme.ui;
        let w = &theme.widgets;
        let Some(Laid { hints, .. }) = &self.laid else {
            return;
        };
        let mut x = x;
        for (key, label) in hints {
            let cap = (key.width + 2.0 * w.key_padding).max(w.key_height);
            let cap_y = mid - w.key_height / 2.0;
            let shape = Shape::rounded(w.key, w.key_height / 2.0);
            list.rect(x, cap_y, cap, w.key_height, &shape);
            let key_y = mid - key.height / 2.0;
            text.draw(list, key, x + (cap - key.width) / 2.0, key_y, |_| {
                w.key_text
            });
            x += cap + w.hint_inner_gap;
            text.draw(list, label, x, mid - label.height / 2.0, |_| ui.text_soft);
            x += label.width + w.hint_gap;
        }
    }

    /// The hints centred on `centre_x`, without a bar: over the pause menu.
    pub fn draw_centred(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        theme: &Theme,
        symbols: Symbols,
        (centre_x, mid): (f32, f32),
    ) {
        self.lay_out(text, theme, symbols);
        let w = &theme.widgets;
        let width = self.laid.as_ref().map_or(0.0, |l| {
            let all: f32 = l
                .hints
                .iter()
                .map(|(key, label)| {
                    (key.width + 2.0 * w.key_padding).max(w.key_height)
                        + w.hint_inner_gap
                        + label.width
                        + w.hint_gap
                })
                .sum();
            all - w.hint_gap
        });
        self.draw_row(list, text, theme, symbols, (centre_x - width / 2.0, mid));
    }

    fn lay_out(&mut self, text: &mut Text, theme: &Theme, symbols: Symbols) {
        let w = &theme.widgets;
        let fresh = self.laid.as_ref().is_some_and(|l| {
            l.symbols == symbols && l.theme == theme.name && l.language == strings::language()
        });
        if !fresh {
            let key = TextStyle::new(w.key_size, w.key_weight).with_line_height(w.key_height);
            let label = TextStyle::new(w.hint_size, w.hint_weight);
            let hints = self
                .items
                .iter()
                .map(|(g, words)| {
                    (
                        text.layout(glyphs::glyph(*g, symbols), key),
                        text.layout(strings::tr(words), label),
                    )
                })
                .collect();
            self.laid = Some(Laid {
                symbols,
                theme: theme.name.clone(),
                language: strings::language(),
                hints,
            });
        }
    }

    /// Different hints from now on (the screen's mode changed).
    pub fn set(&mut self, items: &[(Glyph, &str)]) {
        let items: Vec<(Glyph, String)> =
            items.iter().map(|(g, s)| (*g, (*s).to_owned())).collect();
        if items != self.items {
            self.items = items;
            self.laid = None;
        }
    }
}
