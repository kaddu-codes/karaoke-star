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
    Segment = 3,
    Triangle = 4,
    Diamond = 5,
    Star = 6,
    Crown = 7,
    Cover = 8,
    Triangle3 = 9,
    Ridge = 10,
}

/// The cover texture holds this many thumbnails across and down.
pub const COVER_GRID: u32 = 8;
/// So many covers can be on the GPU at once.
pub const COVER_SLOTS: usize = (COVER_GRID * COVER_GRID) as usize;

/// A thumbnail to copy into a slot of the cover texture before drawing.
pub struct CoverUpload {
    pub slot: usize,
    /// `THUMB_SIZE` squared RGBA pixels.
    pub pixels: Vec<u8>,
}

/// Marker shapes by player slot, SPEC section 8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerShape {
    Circle,
    RoundedSquare,
    Triangle,
    Diamond,
}

impl MarkerShape {
    /// P1 circle, P2 rounded square, P3 triangle, P4 diamond.
    pub fn for_slot(slot: usize) -> MarkerShape {
        match slot {
            0 => MarkerShape::Circle,
            1 => MarkerShape::RoundedSquare,
            2 => MarkerShape::Triangle,
            _ => MarkerShape::Diamond,
        }
    }
}

/// No clipping: everything is inside this.
const NO_CLIP: [f32; 4] = [-1e9, -1e9, 1e9, 1e9];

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
    /// Drawn only inside this: left, top, right, bottom in pixels.
    pub clip: [f32; 4],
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
    /// Thumbnails to put in the cover texture this frame.
    pub cover_uploads: Vec<CoverUpload>,
    /// While set, what is added is cut off outside it (pixels).
    clip: Option<[f32; 4]>,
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
            cover_uploads: Vec::new(),
            clip: None,
            instances: Vec::new(),
            incomplete: false,
        }
    }

    /// Cuts off what is drawn from now on outside `x, y, w, h` (design
    /// units), as for a list that scrolls under a header. `None` ends it.
    pub fn set_clip(&mut self, area: Option<(f32, f32, f32, f32)>) {
        let s = self.scale;
        self.clip = area.map(|(x, y, w, h)| [x * s, y * s, (x + w) * s, (y + h) * s]);
    }

    fn push(&mut self, mut instance: Instance) {
        if let Some(clip) = self.clip {
            instance.clip = clip;
        }
        self.instances.push(instance);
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
        self.push(Instance {
            clip: NO_CLIP,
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

    /// A line from one point to another with round ends, `width` thick.
    pub fn segment(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: Rgba) {
        if color.a <= 0.0 || width <= 0.0 {
            return;
        }
        let s = self.scale;
        let half = width * s / 2.0;
        let (x0, y0, x1, y1) = (from.0 * s, from.1 * s, to.0 * s, to.1 * s);
        let left = x0.min(x1) - half;
        let top = y0.min(y1) - half;
        let w = (x0 - x1).abs() + 2.0 * half;
        let h = (y0 - y1).abs() + 2.0 * half;
        let (cx, cy) = (left + w / 2.0, top + h / 2.0);
        self.push(Instance {
            clip: NO_CLIP,
            rect: [left, top, w, h],
            uv: [x0 - cx, y0 - cy, x1 - cx, y1 - cy],
            fill: rgba(color),
            edge: [0.0; 4],
            glow: [0.0; 4],
            params: [half, 0.0, 0.0, Mode::Segment as u8 as f32],
        });
    }

    /// A filled triangle with these corners, in design units.
    pub fn triangle(&mut self, corners: [(f32, f32); 3], color: Rgba) {
        if color.a <= 0.0 {
            return;
        }
        let s = self.scale;
        let [a, b, c] = corners.map(|(x, y)| (x * s, y * s));
        let left = a.0.min(b.0).min(c.0);
        let top = a.1.min(b.1).min(c.1);
        let w = a.0.max(b.0).max(c.0) - left;
        let h = a.1.max(b.1).max(c.1) - top;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (cx, cy) = (left + w / 2.0, top + h / 2.0);
        self.push(Instance {
            clip: NO_CLIP,
            rect: [left, top, w, h],
            uv: [b.0 - cx, b.1 - cy, c.0 - cx, c.1 - cy],
            fill: rgba(color),
            edge: [0.0; 4],
            glow: [0.0; 4],
            params: [a.0 - cx, a.1 - cy, 0.0, Mode::Triangle3 as u8 as f32],
        });
    }

    /// The area from a line down to `bottom`: the line runs from `from`
    /// to `to`, left to right. Stretches side by side make a ridge without
    /// seams between them.
    pub fn ridge(&mut self, from: (f32, f32), to: (f32, f32), bottom: f32, color: Rgba) {
        if color.a <= 0.0 || to.0 <= from.0 {
            return;
        }
        let s = self.scale;
        let top = from.1.min(to.1);
        if bottom <= top {
            return;
        }
        let rect = [from.0 * s, top * s, (to.0 - from.0) * s, (bottom - top) * s];
        let cy = rect[1] + rect[3] / 2.0;
        self.push(Instance {
            clip: NO_CLIP,
            rect,
            uv: [from.1 * s - cy, to.1 * s - cy, 0.0, 0.0],
            fill: rgba(color),
            edge: [0.0; 4],
            glow: [0.0; 4],
            params: [0.0, 0.0, 0.0, Mode::Ridge as u8 as f32],
        });
    }

    /// A four-pointed star, `size` across, centred on a point and turned by
    /// `angle`: the design's sparkle, a square with a triangle on each side.
    pub fn sparkle_star(&mut self, (cx, cy): (f32, f32), size: f32, angle: f32, color: Rgba) {
        if color.a <= 0.0 || size <= 0.0 {
            return;
        }
        let (sin, cos) = angle.sin_cos();
        let at = |x: f32, y: f32| {
            (
                cx + (x * cos - y * sin) * size,
                cy + (x * sin + y * cos) * size,
            )
        };
        // Inner corners at 12% from the middle, points at 50%.
        let inner = 0.12;
        let corners = [
            at(inner, -inner),
            at(inner, inner),
            at(-inner, inner),
            at(-inner, -inner),
        ];
        let tips = [at(0.5, 0.0), at(0.0, 0.5), at(-0.5, 0.0), at(0.0, -0.5)];
        // The middle as two triangles, then the four points.
        self.triangle([corners[0], corners[1], corners[2]], color);
        self.triangle([corners[0], corners[2], corners[3]], color);
        for (i, tip) in tips.into_iter().enumerate() {
            self.triangle([corners[i], corners[(i + 1) % 4], tip], color);
        }
    }

    /// A singer's marker centred on a point, `size` across, with a glow.
    pub fn marker(
        &mut self,
        centre: (f32, f32),
        size: f32,
        shape: MarkerShape,
        fill: Rgba,
        glow: f32,
        glow_color: Rgba,
    ) {
        let half = size / 2.0;
        let (x, y) = (centre.0 - half, centre.1 - half);
        let look = match shape {
            MarkerShape::Circle => Shape::rounded(fill, half),
            // 22% corners, as in the design.
            MarkerShape::RoundedSquare => Shape::rounded(fill, size * 0.22),
            MarkerShape::Triangle | MarkerShape::Diamond => Shape::filled(fill),
        }
        .with_glow(glow, glow_color);
        let before = self.instances.len();
        self.rect(x, y, size, size, &look);
        let mode = match shape {
            MarkerShape::Triangle => Some(Mode::Triangle),
            MarkerShape::Diamond => Some(Mode::Diamond),
            _ => None,
        };
        if let (Some(mode), Some(instance)) = (mode, self.instances.get_mut(before)) {
            instance.params[3] = mode as u8 as f32;
        }
    }

    /// A five-pointed star centred on a point, `size` across. The part left
    /// of `filled` (0 to 1 of its width) is `fill`, the rest `empty`: for
    /// stars that fill up partly. A glow of `glow` around it, if any.
    pub fn star(
        &mut self,
        centre: (f32, f32),
        size: f32,
        filled: f32,
        fill: Rgba,
        empty: Rgba,
        glow: (f32, Rgba),
    ) {
        let s = self.scale;
        let half = size / 2.0;
        self.push(Instance {
            clip: NO_CLIP,
            rect: [
                (centre.0 - half) * s,
                (centre.1 - half) * s,
                size * s,
                size * s,
            ],
            uv: [filled, 0.0, 0.0, 0.0],
            fill: rgba(fill),
            edge: rgba(empty),
            glow: rgba(glow.1),
            params: [0.0, 0.0, glow.0 * s, Mode::Star as u8 as f32],
        });
    }

    /// The winner's crown, its box's top left at `x`, `y`, `width` across
    /// (it is 80 by 56 in the design), turned by `angle` radians around its
    /// centre. The band at the bottom is `band`.
    pub fn crown(
        &mut self,
        (x, y): (f32, f32),
        width: f32,
        angle: f32,
        (fill, band): (Rgba, Rgba),
        glow: (f32, Rgba),
    ) {
        let s = self.scale;
        let height = width * 56.0 / 80.0;
        self.push(Instance {
            clip: NO_CLIP,
            rect: [x * s, y * s, width * s, height * s],
            uv: [angle, 0.0, 0.0, 0.0],
            fill: rgba(fill),
            edge: rgba(band),
            glow: rgba(glow.1),
            // At least a little padding: the balls stick out of the box.
            params: [0.0, 0.0, glow.0.max(6.0) * s, Mode::Crown as u8 as f32],
        });
    }

    /// The thumbnail in cover slot `slot`, with rounded corners. `alpha`
    /// fades it in.
    pub fn cover(
        &mut self,
        (x, y, w, h): (f32, f32, f32, f32),
        slot: usize,
        radius: f32,
        alpha: f32,
    ) {
        if w <= 0.0 || h <= 0.0 || alpha <= 0.0 || slot >= COVER_SLOTS {
            return;
        }
        let s = self.scale;
        let cell = 1.0 / COVER_GRID as f32;
        let (u, v) = (
            (slot as u32 % COVER_GRID) as f32 * cell,
            (slot as u32 / COVER_GRID) as f32 * cell,
        );
        self.push(Instance {
            clip: NO_CLIP,
            rect: [x * s, y * s, w * s, h * s],
            uv: [u, v, u + cell, v + cell],
            fill: [1.0, 1.0, 1.0, alpha],
            edge: [0.0; 4],
            glow: [0.0; 4],
            params: [radius * s, 0.0, 0.0, Mode::Cover as u8 as f32],
        });
    }

    /// A glyph from the atlas, already in pixels.
    pub(crate) fn glyph(&mut self, pixel_rect: [f32; 4], uv: [f32; 4], color: Rgba) {
        if color.a <= 0.0 {
            return;
        }
        self.push(Instance {
            clip: NO_CLIP,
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
    fn segments_carry_their_ends_from_the_centre() {
        let mut list = DrawList::new(1280, 720, WHITE);
        list.segment((10.0, 20.0), (30.0, 20.0), 4.0, WHITE);
        let instance = list.instances[0];
        assert_eq!(instance.rect, [8.0, 18.0, 24.0, 4.0]);
        assert_eq!(instance.uv, [-10.0, 0.0, 10.0, 0.0]);
        assert_eq!(instance.params[0], 2.0);
        assert_eq!(instance.params[3], Mode::Segment as u8 as f32);
    }

    #[test]
    fn markers_by_slot() {
        let mut list = DrawList::new(1280, 720, WHITE);
        for slot in 0..4 {
            let shape = MarkerShape::for_slot(slot);
            list.marker((100.0, 100.0), 18.0, shape, WHITE, 22.0, WHITE);
        }
        let modes: Vec<f32> = list.instances.iter().map(|i| i.params[3]).collect();
        assert_eq!(modes, [0.0, 0.0, 4.0, 5.0]);
        // The circle is fully round, the square only a little.
        assert_eq!(list.instances[0].params[0], 9.0);
        assert!((list.instances[1].params[0] - 3.96).abs() < 1e-4);
    }

    #[test]
    fn invisible_and_empty_rects_are_skipped() {
        let mut list = DrawList::new(1280, 720, WHITE);
        list.rect(0.0, 0.0, 0.0, 10.0, &Shape::filled(WHITE));
        list.rect(0.0, 0.0, 10.0, 10.0, &Shape::filled(Rgba::TRANSPARENT));
        assert_eq!(list.instance_count(), 0);
    }
}
