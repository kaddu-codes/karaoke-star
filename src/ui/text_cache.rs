//! Laid-out text kept between frames, for screens whose words change now
//! and then (names, scores): laid out when first asked for, then reused.

use std::collections::HashMap;

use crate::gpu::text::{Text, TextBlock, TextStyle};

/// Past this many, everything is laid out again: a screen shows far fewer.
const MAX_BLOCKS: usize = 300;

#[derive(Default)]
pub struct TextCache {
    blocks: HashMap<String, TextBlock>,
}

impl TextCache {
    pub fn get(&mut self, text: &mut Text, words: &str, style: TextStyle) -> &TextBlock {
        let key = format!(
            "{}|{}|{}|{words}",
            style.size, style.line_height, style.weight
        );
        if !self.blocks.contains_key(&key) && self.blocks.len() >= MAX_BLOCKS {
            self.blocks.clear();
        }
        self.blocks
            .entry(key)
            .or_insert_with(|| text.layout(words, style))
    }

    /// Fitted to `max_width` with "…" (`widgets::fitted`).
    pub fn fitted(
        &mut self,
        text: &mut Text,
        words: &str,
        style: TextStyle,
        max_width: f32,
    ) -> &TextBlock {
        let key = format!(
            "{}|{}|{}|{max_width}|{words}",
            style.size, style.line_height, style.weight
        );
        if !self.blocks.contains_key(&key) && self.blocks.len() >= MAX_BLOCKS {
            self.blocks.clear();
        }
        self.blocks
            .entry(key)
            .or_insert_with(|| super::widgets::fitted(text, words, style, max_width))
    }
}
