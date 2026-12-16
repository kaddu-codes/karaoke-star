//! Text: shaping with `cosmic-text`, glyphs drawn into a texture atlas.
//!
//! Figtree and Lilita One (Arcade) are built into the program. Letters they
//! lack (Japanese, Korean and so on) come from the system's fonts through
//! `cosmic-text`'s fallback.
//!
//! Text is shaped once into a `TextBlock` and drawn from it every frame.
//! Glyphs are rasterised the first time they are drawn at a size, and the
//! pixels wait in `pending` until the GPU copies them into the texture.

use std::collections::HashMap;
use std::sync::Arc;

use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent,
    Weight, Wrap, fontdb,
};
use tracing::{debug, info, warn};

use super::atlas::ShelfPacker;
use super::draw::DrawList;
use crate::theme::Rgba;

/// Width and height of the glyph texture. One byte per pixel: 4 MB.
pub const ATLAS_SIZE: u32 = 2048;

const BUILT_IN_FONTS: [&[u8]; 6] = [
    include_bytes!("../../assets/fonts/Figtree-Medium.ttf"),
    include_bytes!("../../assets/fonts/Figtree-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Figtree-Bold.ttf"),
    // The Arcade theme's. One weight only: every Arcade weight is 400.
    include_bytes!("../../assets/fonts/LilitaOne-Regular.ttf"),
    // The Jukebox theme's, each one weight: Righteous for the text,
    // Monoton for the start screen's title.
    include_bytes!("../../assets/fonts/Righteous-Regular.ttf"),
    include_bytes!("../../assets/fonts/Monoton-Regular.ttf"),
];

/// Size, line height and weight, in design units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub line_height: f32,
    pub weight: u16,
}

impl TextStyle {
    pub fn new(size: f32, weight: u16) -> TextStyle {
        TextStyle {
            size,
            line_height: (size * 1.25).ceil(),
            weight,
        }
    }

    pub fn with_line_height(self, line_height: f32) -> TextStyle {
        TextStyle {
            line_height,
            ..self
        }
    }
}

/// Shaped text, ready to draw. One line; no wrapping.
pub struct TextBlock {
    buffer: Buffer,
    pub width: f32,
    pub height: f32,
    pub style: TextStyle,
}

impl TextBlock {
    /// The text it was laid out from (its first line).
    pub fn text(&self) -> &str {
        self.buffer.lines.first().map_or("", |line| line.text())
    }
}

/// Where one glyph's pixels are in the atlas.
#[derive(Debug, Clone, Copy)]
struct AtlasGlyph {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    left: i32,
    top: i32,
}

/// Glyph pixels waiting to be copied to the GPU.
pub struct Upload {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub struct Text {
    fonts: FontSystem,
    swash: SwashCache,
    family: String,
    packer: ShelfPacker,
    /// `None` for glyphs with nothing to draw, such as spaces.
    glyphs: HashMap<CacheKey, Option<AtlasGlyph>>,
    pending: Vec<Upload>,
    /// The atlas ran out of room this frame: start over next frame.
    full: bool,
}

impl Text {
    /// Loads the built-in fonts and finds the system's. This reads every
    /// font on the system, which takes a while (longest in debug builds), so
    /// call it on a worker thread.
    pub fn load(family: &str) -> Text {
        let started = std::time::Instant::now();
        let built_in = BUILT_IN_FONTS
            .iter()
            .map(|bytes| fontdb::Source::Binary(Arc::new(*bytes)));
        let fonts = FontSystem::new_with_fonts(built_in);
        let text = Text::with_fonts(fonts, family);
        info!(
            "fonts loaded in {:.0} ms ({} faces)",
            started.elapsed().as_secs_f64() * 1000.0,
            text.fonts.db().len()
        );
        text
    }

    /// Only the built-in fonts, without reading the system's: quick, for
    /// tests that lay text out.
    #[cfg(test)]
    pub fn built_in_only() -> Text {
        let mut db = fontdb::Database::new();
        for bytes in BUILT_IN_FONTS {
            db.load_font_data(bytes.to_vec());
        }
        Text::with_fonts(
            FontSystem::new_with_locale_and_db("en".into(), db),
            "Figtree",
        )
    }

    fn with_fonts(fonts: FontSystem, family: &str) -> Text {
        let found = fonts
            .db()
            .faces()
            .any(|face| face.families.iter().any(|(name, _)| name == family));
        if !found {
            warn!("font {family:?} not found; using the system's default");
        }
        Text {
            fonts,
            swash: SwashCache::new(),
            family: family.to_owned(),
            packer: ShelfPacker::new(ATLAS_SIZE),
            glyphs: HashMap::new(),
            pending: Vec::new(),
            full: false,
        }
    }

    /// Lays out later text in another family, for a theme switched live.
    /// Glyphs already in the atlas stay: each knows its own font.
    pub fn set_family(&mut self, family: &str) {
        if self.family != family {
            let found = self
                .fonts
                .db()
                .faces()
                .any(|face| face.families.iter().any(|(name, _)| name == family));
            if !found {
                warn!("font {family:?} not found; using the system's default");
            }
            self.family = family.to_owned();
        }
    }

    /// Shapes one line of text.
    pub fn layout(&mut self, text: &str, style: TextStyle) -> TextBlock {
        self.layout_spans(&[(text, 0)], style)
    }

    /// Shapes one line made of spans. Each span's number comes back when
    /// drawing, so spans can have their own colours (lyric syllables).
    pub fn layout_spans(&mut self, spans: &[(&str, usize)], style: TextStyle) -> TextBlock {
        let metrics = Metrics::new(style.size.max(1.0), style.line_height.max(1.0));
        let mut buffer = Buffer::new(&mut self.fonts, metrics);
        buffer.set_wrap(Wrap::None);
        buffer.set_size(None, None);
        let attrs = Attrs::new()
            .family(Family::Name(&self.family))
            .weight(Weight(style.weight));
        // Line breaks inside a span would make more lines: draw them as spaces.
        let cleaned: Vec<String> = spans
            .iter()
            .map(|(text, _)| text.replace(['\n', '\r'], " "))
            .collect();
        buffer.set_rich_text(
            cleaned
                .iter()
                .zip(spans)
                .map(|(text, (_, id))| (text.as_str(), attrs.clone().metadata(*id))),
            &attrs,
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(&mut self.fonts, false);
        let width = buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0, f32::max);
        let lines = buffer.layout_runs().count().max(1);
        TextBlock {
            buffer,
            width,
            height: lines as f32 * style.line_height,
            style,
        }
    }

    /// Draws `block` with its top left at `x`, `y` (design units). `color`
    /// gives each span's colour from its number.
    pub fn draw(
        &mut self,
        list: &mut DrawList,
        block: &TextBlock,
        x: f32,
        y: f32,
        color: impl Fn(usize) -> Rgba,
    ) {
        self.draw_lifted(list, block, (x, y), color, |_| 0.0);
    }

    /// Like `draw`, with each span moved up or down by `lift` design units
    /// (by its id, as `color` gets it): the syllable being sung.
    pub fn draw_lifted(
        &mut self,
        list: &mut DrawList,
        block: &TextBlock,
        (x, y): (f32, f32),
        color: impl Fn(usize) -> Rgba,
        lift: impl Fn(usize) -> f32,
    ) {
        let scale = list.scale;
        for run in block.buffer.layout_runs() {
            for glyph in run.glyphs {
                let dy = lift(glyph.metadata);
                let physical = glyph.physical((x * scale, (y + dy + run.line_y) * scale), scale);
                let Some(entry) = self.atlas_glyph(physical.cache_key) else {
                    if self.full {
                        list.incomplete = true;
                    }
                    continue;
                };
                let size = ATLAS_SIZE as f32;
                let rect = [
                    (physical.x + entry.left) as f32,
                    (physical.y - entry.top) as f32,
                    entry.width as f32,
                    entry.height as f32,
                ];
                let uv = [
                    entry.x as f32 / size,
                    entry.y as f32 / size,
                    (entry.x + entry.width) as f32 / size,
                    (entry.y + entry.height) as f32 / size,
                ];
                list.glyph(rect, uv, color(glyph.metadata));
            }
        }
    }

    /// Call before drawing a frame.
    pub(crate) fn begin_frame(&mut self) {
        if self.full {
            debug!("glyph atlas full: starting over");
            self.packer.clear();
            self.glyphs.clear();
            self.pending.clear();
            self.full = false;
        }
    }

    pub(crate) fn take_uploads(&mut self) -> Vec<Upload> {
        std::mem::take(&mut self.pending)
    }

    /// The glyph's place in the atlas, drawing it there first if needed.
    fn atlas_glyph(&mut self, key: CacheKey) -> Option<AtlasGlyph> {
        if let Some(entry) = self.glyphs.get(&key) {
            return *entry;
        }
        if self.full {
            return None;
        }
        let image = self.swash.get_image_uncached(&mut self.fonts, key);
        let entry = match image {
            // Colour glyphs (emoji) aren't drawn yet.
            Some(image)
                if image.content == SwashContent::Mask
                    && image.placement.width > 0
                    && image.placement.height > 0 =>
            {
                let (width, height) = (image.placement.width, image.placement.height);
                let Some((x, y)) = self.packer.allocate(width, height) else {
                    self.full = true;
                    return None;
                };
                self.pending.push(Upload {
                    x,
                    y,
                    width,
                    height,
                    pixels: image.data,
                });
                Some(AtlasGlyph {
                    x,
                    y,
                    width,
                    height,
                    left: image.placement.left,
                    top: image.placement.top,
                })
            }
            _ => None,
        };
        self.glyphs.insert(key, entry);
        entry
    }
}

#[cfg(test)]
mod font_tests {
    use super::*;

    #[test]
    fn every_theme_font_is_built_in() {
        let text = Text::built_in_only();
        for family in ["Figtree", "Lilita One", "Righteous", "Monoton"] {
            let found = text
                .fonts
                .db()
                .faces()
                .any(|face| face.families.iter().any(|(name, _)| name == family));
            assert!(found, "{family}");
        }
    }
}
