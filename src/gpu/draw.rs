//! A frame's drawing, built on the CPU and handed to the GPU in one go.
//!
//! Screens work in design units: the 1280x720 design, scaled by
//! `min(width / 1280, height / 720)` (SPEC section 8). A wider or taller
//! window gives more design units in that direction, so backgrounds and the
//! note area can extend to fill it.

use super::backdrop::Backdrop;
use crate::theme::Rgba;

pub const DESIGN_WIDTH: f32 = 1280.0;
pub const DESIGN_HEIGHT: f32 = 720.0;

/// What the shader does with an instance. Must match `shaders/quad.frag`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Shape = 0,
    Glyph = 1,
    Hatched = 2,
}

/// One rectangle or glyph, as the shader reads it. Pixels, straight alpha.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instance {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub fill: [f32; 4],
    pub edge: [f32; 4],
    pub glow: [f32; 4],
    /// radius, outline width, glow radius, mode
    pub params: [f32; 4],
}

/// How a rectangle looks. Sizes in design units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub fill: Rgba,
    pub radius: f32,
    pub outline: f32,
    pub edge: Rgba,
    pub glow: f32,
    pub glow_color: Rgba,
    /// Diagonal stripes this far apart, or 0 for none.
    pub hatch: f32,
}

impl Shape {
    pub fn filled(fill: Rgba) -> Shape {
        Shape {
            fill,
            radius: 0.0,
            outline: 0.0,
            edge: Rgba::TRANSPARENT,
            glow: 0.0,
            glow_color: Rgba::TRANSPARENT,
            hatch: 0.0,
        }
    }

    pub fn rounded(fill: Rgba, radius: f32) -> Shape {
        Shape {
            radius,
            ..Shape::filled(fill)
        }
    }

    pub fn with_outline(self, width: f32, edge: Rgba) -> Shape {
        Shape {
            outline: width,
            edge,
            ..self
        }
    }

    pub fn with_glow(self, radius: f32, color: Rgba) -> Shape {
        Shape {
            glow: radius,
            glow_color: color,
            ..self
        }
    }

    pub fn with_hatch(self, spacing: f32) -> Shape {
        Shape {
            hatch: spacing,
            ..self
        }
    }

    /// Everything faded by `factor`, for fading parts of the screen.
    pub fn faded(self, factor: f32) -> Shape {
        Shape {
            fill: self.fill.faded(factor),
            edge: self.edge.faded(factor),
            glow_color: self.glow_color.faded(factor),
            ..self
        }
    }
}

fn rgba(c: Rgba) -> [f32; 4] {
    [c.r, c.g, c.b, c.a]
}

pub struct DrawList {
    /// Pixels per design unit.
    pub scale: f32,
    /// The window's size in design units: at least 1280x720 in one direction.
    pub width: f32,
    pub height: f32,
    pub clear: Rgba,
    /// A video frame or picture behind everything, filling the window.
    pub backdrop: Option<Backdrop>,
    pub(crate) instances: Vec<Instance>,
    /// Set when something could not be drawn this frame (the glyph atlas
    /// was full) and the next frame should be drawn soon to fix it.
    pub(crate) incomplete: bool,
}

impl DrawList {
    /// A list for a window of `pixel_width` by `pixel_height`.
    pub fn new(pixel_width: u32, pixel_height: u32, clear: Rgba) -> DrawList {
        let (w, h) = (pixel_width.max(1) as f32, pixel_height.max(1) as f32);
        let scale = (w / DESIGN_WIDTH).min(h / DESIGN_HEIGHT);
        DrawList {
            scale,
            width: w / scale,
            height: h / scale,
            clear,
            backdrop: None,
            instances: Vec::new(),
            incomplete: false,
        }
    }

    /// Extra design units above and below the 720 of the design, split
    /// evenly: add to every y to centre the layout vertically.
    pub fn top_offset(&self) -> f32 {
        (self.height - DESIGN_HEIGHT) / 2.0
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, shape: &Shape) {
        if w <= 0.0 || h <= 0.0 || (shape.fill.a <= 0.0 && shape.edge.a <= 0.0) {
            return;
        }
        let s = self.scale;
        let mode = if shape.hatch > 0.0 {
            Mode::Hatched
        } else {
            Mode::Shape
        };
        let hatch = shape.hatch * s;
        self.instances.push(Instance {
            rect: [x * s, y * s, w * s, h * s],
            uv: [hatch, hatch, hatch, hatch],
            fill: rgba(shape.fill),
            edge: rgba(shape.edge),
            glow: rgba(shape.glow_color),
            params: [
                shape.radius * s,
                shape.outline * s,
                shape.glow * s,
                mode as u8 as f32,
            ],
        });
    }

    /// A glyph from the atlas, already in pixels.
    pub(crate) fn glyph(&mut self, pixel_rect: [f32; 4], uv: [f32; 4], color: Rgba) {
        if color.a <= 0.0 {
            return;
        }
        self.instances.push(Instance {
            rect: pixel_rect,
            uv,
            fill: rgba(color),
            edge: [0.0; 4],
            glow: [0.0; 4],
            params: [0.0, 0.0, 0.0, Mode::Glyph as u8 as f32],
        });
    }

    /// True if something was left out and the next frame should come soon.
    pub fn is_incomplete(&self) -> bool {
        self.incomplete
    }

    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Rgba = Rgba {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };

    #[test]
    fn design_size_scales_one_to_one() {
        let list = DrawList::new(1280, 720, WHITE);
        assert_eq!((list.scale, list.width, list.height), (1.0, 1280.0, 720.0));
        assert_eq!(list.top_offset(), 0.0);
    }

    #[test]
    fn other_shapes_extend_one_direction() {
        // 4K: twice as big in both.
        let list = DrawList::new(3840, 2160, WHITE);
        assert_eq!((list.scale, list.width, list.height), (3.0, 1280.0, 720.0));
        // Steam Deck, 16:10: taller.
        let list = DrawList::new(1280, 800, WHITE);
        assert_eq!((list.scale, list.width, list.height), (1.0, 1280.0, 800.0));
        assert_eq!(list.top_offset(), 40.0);
        // Ultrawide: wider.
        let list = DrawList::new(2560, 720, WHITE);
        assert_eq!((list.width, list.height), (2560.0, 720.0));
    }

    #[test]
    fn rects_are_scaled_to_pixels() {
        let mut list = DrawList::new(2560, 1440, WHITE);
        list.rect(10.0, 20.0, 30.0, 40.0, &Shape::rounded(WHITE, 5.0));
        let instance = list.instances[0];
        assert_eq!(instance.rect, [20.0, 40.0, 60.0, 80.0]);
        assert_eq!(instance.params[0], 10.0);
    }

    #[test]
    fn invisible_and_empty_rects_are_skipped() {
        let mut list = DrawList::new(1280, 720, WHITE);
        list.rect(0.0, 0.0, 0.0, 10.0, &Shape::filled(WHITE));
        list.rect(0.0, 0.0, 10.0, 10.0, &Shape::filled(Rgba::TRANSPARENT));
        assert_eq!(list.instance_count(), 0);
    }
}
