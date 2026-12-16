//! The controller buttons shown on screen elements, such as the X on the
//! search field: laid out once for the symbols of the controller used
//! last, and again when those or the theme change.

use crate::gpu::text::{Text, TextBlock};
use crate::input::glyphs::{self, Glyph, Symbols};
use crate::theme::Theme;
use crate::ui::widgets;

pub struct KeyCaps {
    wanted: Vec<Glyph>,
    laid: Option<(Symbols, String, Vec<TextBlock>)>,
}

impl KeyCaps {
    pub fn new(wanted: &[Glyph]) -> KeyCaps {
        KeyCaps {
            wanted: wanted.to_vec(),
            laid: None,
        }
    }

    /// Call before drawing, each frame.
    pub fn prepare(&mut self, text: &mut Text, theme: &Theme, symbols: Symbols) {
        let fresh = self
            .laid
            .as_ref()
            .is_some_and(|(s, t, _)| *s == symbols && *t == theme.name);
        if !fresh {
            let style = widgets::key_style(theme);
            let blocks = self
                .wanted
                .iter()
                .map(|g| text.layout(glyphs::glyph(*g, symbols), style))
                .collect();
            self.laid = Some((symbols, theme.name.clone(), blocks));
        }
    }

    /// The cap for `glyph`, once `prepare` ran and if it was asked for.
    pub fn get(&self, glyph: Glyph) -> Option<&TextBlock> {
        let at = self.wanted.iter().position(|g| *g == glyph)?;
        self.laid.as_ref()?.2.get(at)
    }
}
