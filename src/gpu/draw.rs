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
    Ring = 11,
    Record = 12,
}

/// The records' look (a theme's `[records]`), the same for every record in
/// a frame: the shader gets it once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecordLook {
    pub disc: Rgba,
    pub groove: Rgba,
    pub rim: Rgba,
    pub streak: Rgba,
    pub hole: Rgba,
    pub mark: Rgba,
    /// Design units from one groove to the next.
    pub groove_spacing: f32,
    /// The hole's radius, as a part of the record's.
    pub hole_size: f32,
    /// The plain label's mark's radius, as a part of the label's.
    pub mark_size: f32,
}

/// What a record's label shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecordLabel {
    /// The plain label's colour, under the cover while it fades in.
    pub color: Rgba,
    /// A ring on the plain label; transparent for none.
    pub ring: Rgba,
    /// A pale mark on the plain label, so it can be seen to turn.
    pub mark: bool,
    /// The cover slot, and how far it shows (0 to 1).
    pub cover: Option<(usize, f32)>,
}

/// One record to draw. Design units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Record {
    pub centre: (f32, f32),
    pub diameter: f32,
    /// The label's part of the diameter.
    pub label_part: f32,
    /// The label's turn, radians, clockwise.
    pub angle: f32,
    pub label: RecordLabel,
    /// Fades the whole record.
    pub alpha: f32,
    /// Only the label (and the hole): a new label fading in over the old.
    pub only_label: bool,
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
    /// A video frame, picture or the visualiser behind everything, filling the window.
    pub backdrop: Option<Backdrop>,
    /// Thumbnails to put in the cover texture this frame.
    pub cover_uploads: Vec<CoverUpload>,
    /// While set, what is added is cut off outside it (pixels).
    clip: Option<[f32; 4]>,
    pub(crate) instances: Vec<Instance>,
    /// Set when something could not be drawn this frame (the glyph atlas
    /// was full) and the next frame should be drawn soon to fix it.
    pub(crate) incomplete: bool,
    /// The records' look for the shader, once a record is drawn.
    pub(crate) records: Option<RecordLook>,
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
            records: None,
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
        self.glowing_segment(from, to, width, color, (0.0, Rgba::TRANSPARENT));
    }

    /// A line as `segment`, with a soft glow of `glow` (radius, colour)
    /// round it: a neon tube.
    pub fn glowing_segment(
        &mut self,
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        color: Rgba,
        (glow, glow_color): (f32, Rgba),
    ) {
        if (color.a <= 0.0 && glow_color.a <= 0.0) || width <= 0.0 {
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
            glow: rgba(glow_color),
            params: [half, 0.0, glow * s, Mode::Segment as u8 as f32],
        });
    }

    /// A piece of a rounded rectangle's outline, as a neon tube: the
    /// outline of `ring` (centre x, centre y, half width, half height) with
    /// round corners of `radius`, `width` thick, glowing. Only the part in
    /// `area` (x, y, w, h) is drawn, and of its glow only what is inside
    /// `keep` (left, top, right, bottom): pieces that meet don't overlap.
    /// The colour runs from `colors.0` at the area's left to `colors.1` at
    /// its right. All in design units.
    #[allow(clippy::too_many_arguments)]
    pub fn ring_piece(
        &mut self,
        (x, y, w, h): (f32, f32, f32, f32),
        keep: (f32, f32, f32, f32),
        (rx, ry, rw, rh): (f32, f32, f32, f32),
        radius: f32,
        width: f32,
        colors: (Rgba, Rgba),
        (glow, glow_color): (f32, Rgba),
    ) {
        let seen = colors.0.a > 0.0 || colors.1.a > 0.0 || glow_color.a > 0.0;
        if !seen || w <= 0.0 || h <= 0.0 {
            return;
        }
        let s = self.scale;
        let (cx, cy) = ((x + w / 2.0) * s, (y + h / 2.0) * s);
        self.instances.push(Instance {
            clip: [keep.0 * s, keep.1 * s, keep.2 * s, keep.3 * s],
            rect: [x * s, y * s, w * s, h * s],
            uv: [rx * s - cx, ry * s - cy, rw * s, rh * s],
            fill: rgba(colors.0),
            edge: rgba(colors.1),
            glow: rgba(glow_color),
            params: [radius * s, width * s, glow * s, Mode::Ring as u8 as f32],
        });
    }

    /// A triangle with these corners, rounded by `radius`, grown by `grow`
    /// all round (for an outline drawn under it). Made of a smaller
    /// triangle and round-ended lines along its sides.
    pub fn rounded_triangle(
        &mut self,
        corners: [(f32, f32); 3],
        radius: f32,
        grow: f32,
        color: Rgba,
    ) {
        let inner = inset(corners, radius);
        self.triangle(inner, color);
        let width = 2.0 * (radius + grow);
        for i in 0..3 {
            self.segment(inner[i], inner[(i + 1) % 3], width, color);
        }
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

    /// A vinyl record (shaders/quad.frag, `record`). Only one look per
    /// frame: the last one given wins.
    pub fn record(&mut self, look: &RecordLook, record: &Record) {
        let s = self.scale;
        let d = record.diameter * s;
        if d <= 0.0 || record.alpha <= 0.0 {
            return;
        }
        let (cx, cy) = (record.centre.0 * s, record.centre.1 * s);
        let on_screen = cx + d / 2.0 >= 0.0
            && cy + d / 2.0 >= 0.0
            && cx - d / 2.0 <= self.width * s
            && cy - d / 2.0 <= self.height * s;
        if !on_screen {
            return;
        }
        self.records = Some(*look);
        let label = &record.label;
        let cell = 1.0 / COVER_GRID as f32;
        let flags = f32::from(u8::from(record.only_label)) + 2.0 * f32::from(u8::from(label.mark));
        // Numbers, not colours, go where nothing treats them as colours
        // (`darken_since` scales fill, edge and glow).
        let cover = match label.cover {
            Some((slot, shown)) if slot < COVER_SLOTS && shown > 0.0 => [
                (slot as u32 % COVER_GRID) as f32 * cell,
                (slot as u32 / COVER_GRID) as f32 * cell,
                shown.min(1.0),
                flags,
            ],
            _ => [0.0, 0.0, 0.0, flags],
        };
        let fill = Rgba {
            a: record.alpha.min(1.0),
            ..label.color
        };
        self.push(Instance {
            clip: NO_CLIP,
            rect: [cx - d / 2.0, cy - d / 2.0, d, d],
            uv: cover,
            fill: rgba(fill),
            edge: rgba(label.ring),
            glow: [0.0; 4],
            params: [
                record.angle,
                record.label_part,
                0.0,
                Mode::Record as u8 as f32,
            ],
        });
    }

    /// The records' look as the shader takes it: colours, then the groove
    /// spacing in pixels, the hole's and the mark's size and the cover
    /// texture's width, and a cover cell's size in it. Zero when no
    /// record is drawn.
    pub(crate) fn record_uniforms(&self, cover_texture: f32) -> [[f32; 4]; 8] {
        let Some(l) = self.records else {
            return [[0.0; 4]; 8];
        };
        [
            rgba(l.disc),
            rgba(l.groove),
            rgba(l.rim),
            rgba(l.streak),
            rgba(l.hole),
            rgba(l.mark),
            [
                l.groove_spacing * self.scale,
                l.hole_size,
                l.mark_size,
                cover_texture,
            ],
            [1.0 / COVER_GRID as f32, 0.0, 0.0, 0.0],
        ]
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

    /// Where the next shape goes: pass it to `shift_since` to move what is
    /// drawn after it.
    pub fn mark(&self) -> usize {
        self.instances.len()
    }

    /// Moves everything added since `mark` by `(dx, dy)` design units and
    /// fades it by `alpha` (1 leaves it): a panel or screen sliding in.
    pub fn shift_since(&mut self, mark: usize, (dx, dy): (f32, f32), alpha: f32) {
        let (dx, dy) = (dx * self.scale, dy * self.scale);
        let alpha = alpha.clamp(0.0, 1.0);
        for instance in self.instances.iter_mut().skip(mark) {
            // Everything else is relative to the rect, so moving it moves
            // the shape.
            instance.rect[0] += dx;
            instance.rect[1] += dy;
            if instance.clip != NO_CLIP {
                instance.clip[0] += dx;
                instance.clip[1] += dy;
                instance.clip[2] += dx;
                instance.clip[3] += dy;
            }
            instance.fill[3] *= alpha;
            instance.edge[3] *= alpha;
            instance.glow[3] *= alpha;
        }
    }

    /// Grows the text drawn since `mark` by `factor` (1 leaves it) about
    /// `centre` (design units): a title pulsing. Only glyphs; other shapes
    /// keep sizes of their own and are left as they are.
    pub fn grow_text_since(&mut self, mark: usize, centre: (f32, f32), factor: f32) {
        let (cx, cy) = (centre.0 * self.scale, centre.1 * self.scale);
        for instance in self.instances.iter_mut().skip(mark) {
            if instance.params[3] != Mode::Glyph as u8 as f32 {
                continue;
            }
            let r = &mut instance.rect;
            r[0] = cx + (r[0] - cx) * factor;
            r[1] = cy + (r[1] - cy) * factor;
            r[2] *= factor;
            r[3] *= factor;
        }
    }

    /// Makes what was drawn since `mark` darker: its colours times
    /// `factor` (0 black, 1 as it was), not more see-through.
    pub fn darken_since(&mut self, mark: usize, factor: f32) {
        let f = factor.clamp(0.0, 1.0);
        for instance in self.instances.iter_mut().skip(mark) {
            for color in [&mut instance.fill, &mut instance.edge, &mut instance.glow] {
                for channel in color.iter_mut().take(3) {
                    *channel *= f;
                }
            }
        }
    }

    /// True if something was left out and the next frame should come soon.
    pub fn is_incomplete(&self) -> bool {
        self.incomplete
    }

    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }
}

/// The triangle `by` inside `corners` on every side: scaled towards the
/// centre of its inscribed circle. A point if it is too small for that.
pub fn inset(corners: [(f32, f32); 3], by: f32) -> [(f32, f32); 3] {
    let [a, b, c] = corners;
    let len = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).hypot(p.1 - q.1);
    let (la, lb, lc) = (len(b, c), len(c, a), len(a, b));
    let perimeter = la + lb + lc;
    let area = ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs() / 2.0;
    if perimeter <= 0.0 || area <= 0.0 {
        return corners;
    }
    let centre = (
        (la * a.0 + lb * b.0 + lc * c.0) / perimeter,
        (la * a.1 + lb * b.1 + lc * c.1) / perimeter,
    );
    let inradius = 2.0 * area / perimeter;
    let keep = (1.0 - by / inradius).max(0.0);
    corners.map(|p| {
        (
            centre.0 + (p.0 - centre.0) * keep,
            centre.1 + (p.1 - centre.1) * keep,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inset_moves_every_side_in_by_the_same() {
        // A right triangle with legs 3 and 4: inradius 1, centre (1, 1).
        let t = inset([(0.0, 0.0), (4.0, 0.0), (0.0, 3.0)], 0.5);
        // The legs on the axes move in by 0.5.
        assert!((t[0].0 - 0.5).abs() < 1e-5 && (t[0].1 - 0.5).abs() < 1e-5);
        assert!((t[1].1 - 0.5).abs() < 1e-5 && (t[2].0 - 0.5).abs() < 1e-5);
        // Too far in: the centre.
        assert_eq!(
            inset([(0.0, 0.0), (4.0, 0.0), (0.0, 3.0)], 5.0)[0],
            (1.0, 1.0)
        );
    }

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
    fn text_grows_about_its_centre_and_shapes_stay() {
        let mut list = DrawList::new(1280, 720, WHITE);
        list.rect(0.0, 0.0, 10.0, 10.0, &Shape::filled(WHITE));
        let mark = list.mark();
        list.glyph([90.0, 40.0, 20.0, 20.0], [0.0; 4], WHITE);
        list.rect(0.0, 0.0, 10.0, 10.0, &Shape::filled(WHITE));
        list.grow_text_since(mark, (100.0, 50.0), 2.0);
        assert_eq!(list.instances[1].rect, [80.0, 30.0, 40.0, 40.0]);
        assert_eq!(list.instances[0].rect, [0.0, 0.0, 10.0, 10.0]);
        assert_eq!(list.instances[2].rect, [0.0, 0.0, 10.0, 10.0]);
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

    #[test]
    fn shifting_moves_and_fades_only_what_came_after() {
        let mut list = DrawList::new(1280, 720, Rgba::TRANSPARENT);
        let white = Rgba {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        list.rect(0.0, 0.0, 10.0, 10.0, &Shape::filled(white));
        let mark = list.mark();
        list.rect(5.0, 5.0, 10.0, 10.0, &Shape::filled(white));
        list.shift_since(mark, (3.0, -2.0), 0.5);
        assert_eq!(list.instances[0].rect, [0.0, 0.0, 10.0, 10.0]);
        assert_eq!(list.instances[1].rect, [8.0, 3.0, 10.0, 10.0]);
        assert_eq!(list.instances[1].fill[3], 0.5);
    }
}
