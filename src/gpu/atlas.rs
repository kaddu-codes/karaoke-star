//! Space in the glyph texture: a shelf packer. Glyphs go left to right in
//! rows ("shelves") as tall as the tallest glyph in them. When the texture
//! is full, everything is thrown away and glyphs are drawn in again as
//! needed. That is rare: one song's lyrics need a few hundred glyphs.
//!
//! Pure: it only hands out rectangles.

/// Gap around each glyph, so neighbours don't bleed in when sampled.
const PADDING: u32 = 1;

#[derive(Debug)]
pub struct ShelfPacker {
    size: u32,
    shelves: Vec<Shelf>,
}

#[derive(Debug, Clone, Copy)]
struct Shelf {
    y: u32,
    height: u32,
    used_width: u32,
}

impl ShelfPacker {
    pub fn new(size: u32) -> Self {
        ShelfPacker {
            size,
            shelves: Vec::new(),
        }
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn clear(&mut self) {
        self.shelves.clear();
    }

    /// Finds room for `width` by `height`. Returns the top-left corner, or
    /// `None` when the texture is full.
    pub fn allocate(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        let (w, h) = (width + PADDING, height + PADDING);
        if w > self.size || h > self.size {
            return None;
        }
        // The lowest shelf it fits on without wasting more than half of it.
        let size = self.size;
        let best = self
            .shelves
            .iter_mut()
            .filter(|s| s.height >= h && s.height <= h * 2 && s.used_width + w <= size)
            .min_by_key(|s| s.height);
        if let Some(shelf) = best {
            let x = shelf.used_width;
            shelf.used_width += w;
            return Some((x, shelf.y));
        }
        let y = self.shelves.last().map_or(0, |s| s.y + s.height);
        if y + h > self.size {
            return None;
        }
        self.shelves.push(Shelf {
            y,
            height: h,
            used_width: w,
        });
        Some((0, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlaps(a: (u32, u32, u32, u32), b: (u32, u32, u32, u32)) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }

    #[test]
    fn glyphs_never_overlap_and_stay_inside() {
        let mut packer = ShelfPacker::new(256);
        let mut placed = Vec::new();
        for i in 0..200u32 {
            let (w, h) = (5 + i * 7 % 23, 8 + i * 5 % 19);
            let Some((x, y)) = packer.allocate(w, h) else {
                break;
            };
            assert!(x + w <= 256 && y + h <= 256);
            let rect = (x, y, w, h);
            assert!(placed.iter().all(|&other| !overlaps(rect, other)));
            placed.push(rect);
        }
        assert!(placed.len() > 50, "only {} fitted", placed.len());
    }

    #[test]
    fn full_then_cleared() {
        let mut packer = ShelfPacker::new(64);
        let mut count = 0;
        while packer.allocate(30, 30).is_some() {
            count += 1;
        }
        assert_eq!(count, 4);
        assert_eq!(packer.allocate(100, 10), None, "too wide for any texture");
        packer.clear();
        assert_eq!(packer.allocate(30, 30), Some((0, 0)));
    }
}
