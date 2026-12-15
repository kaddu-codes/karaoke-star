//! The built-in profile pictures: simple animal faces drawn from circles,
//! ellipses and triangles into RGBA pixels, in the style of design `04`.
//! They go to the GPU like covers do. Pure.
//!
//! These colours belong to the pictures, like a cover's, not to the
//! interface, so they live here and not in the themes (rule 7).

/// Picture side in pixels: the same as a cover thumbnail.
pub const SIZE: u32 = crate::library::thumbs::THUMB_SIZE;
/// Samples per pixel side, for smooth edges.
const SAMPLES: u32 = 3;

#[derive(Debug, Clone, Copy)]
enum Ears {
    /// Pointed: cat, fox, bird.
    Pointed,
    /// Round: bear, panda, koala.
    Round(f32),
    /// Long: bunny.
    Long,
    /// Eyes on top: frog.
    Bulging,
}

#[derive(Debug, Clone, Copy)]
struct Animal {
    background: u32,
    face: u32,
    ears: Ears,
    ear: u32,
    snout: u32,
    nose: u32,
    eye: u32,
}

/// The pictures new profiles get, in turn.
const ANIMALS: [Animal; 8] = [
    // Cat
    Animal {
        background: 0x1f4e6b,
        face: 0xf2b872,
        ears: Ears::Pointed,
        ear: 0xf2b872,
        snout: 0xfbe6c4,
        nose: 0x5e2416,
        eye: 0x2a1608,
    },
    // Bear
    Animal {
        background: 0xb5532f,
        face: 0x7a4a2c,
        ears: Ears::Round(14.0),
        ear: 0x7a4a2c,
        snout: 0xe8c79c,
        nose: 0x2a1608,
        eye: 0x140a04,
    },
    // Bunny
    Animal {
        background: 0x2f6b5a,
        face: 0xf3ece6,
        ears: Ears::Long,
        ear: 0xf3ece6,
        snout: 0xffffff,
        nose: 0xd9778a,
        eye: 0x2b2230,
    },
    // Bird
    Animal {
        background: 0x4a3f8c,
        face: 0x8fb7c9,
        ears: Ears::Pointed,
        ear: 0x8fb7c9,
        snout: 0xdcecf2,
        nose: 0xf0a03c,
        eye: 0x152430,
    },
    // Fox
    Animal {
        background: 0x2d5a3d,
        face: 0xe07a3c,
        ears: Ears::Pointed,
        ear: 0xe07a3c,
        snout: 0xfff4e6,
        nose: 0x2a1608,
        eye: 0x2a1608,
    },
    // Panda
    Animal {
        background: 0x5a7d9a,
        face: 0xf4f4f4,
        ears: Ears::Round(13.0),
        ear: 0x23262b,
        snout: 0xffffff,
        nose: 0x23262b,
        eye: 0x23262b,
    },
    // Koala
    Animal {
        background: 0xc27a4a,
        face: 0x9aa3ad,
        ears: Ears::Round(17.0),
        ear: 0x9aa3ad,
        snout: 0xc9d0d8,
        nose: 0x2a2f36,
        eye: 0x1c2026,
    },
    // Frog
    Animal {
        background: 0x8c3f78,
        face: 0x8cc468,
        ears: Ears::Bulging,
        ear: 0x8cc468,
        snout: 0xd3ecb9,
        nose: 0x5f8f45,
        eye: 0x16260c,
    },
];

pub const COUNT: usize = ANIMALS.len();

const GUEST_BACKGROUND: u32 = 0x5b6472;
const GUEST_FIGURE: u32 = 0xc9d0d8;

/// A shape on a 100 by 100 canvas.
#[derive(Debug, Clone, Copy)]
enum Shape {
    Ellipse { x: f32, y: f32, rx: f32, ry: f32 },
    Triangle([(f32, f32); 3]),
}

impl Shape {
    fn circle(x: f32, y: f32, r: f32) -> Shape {
        Shape::Ellipse { x, y, rx: r, ry: r }
    }

    fn contains(self, px: f32, py: f32) -> bool {
        match self {
            Shape::Ellipse { x, y, rx, ry } => {
                let (dx, dy) = ((px - x) / rx, (py - y) / ry);
                dx * dx + dy * dy <= 1.0
            }
            Shape::Triangle([a, b, c]) => {
                let side = |p: (f32, f32), q: (f32, f32)| {
                    (q.0 - p.0) * (py - p.1) - (q.1 - p.1) * (px - p.0)
                };
                let (s1, s2, s3) = (side(a, b), side(b, c), side(c, a));
                (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0)
            }
        }
    }

    /// Left, top, right, bottom.
    fn bounds(self) -> (f32, f32, f32, f32) {
        match self {
            Shape::Ellipse { x, y, rx, ry } => (x - rx, y - ry, x + rx, y + ry),
            Shape::Triangle(p) => (
                p.iter().map(|q| q.0).fold(f32::MAX, f32::min),
                p.iter().map(|q| q.1).fold(f32::MAX, f32::min),
                p.iter().map(|q| q.0).fold(f32::MIN, f32::max),
                p.iter().map(|q| q.1).fold(f32::MIN, f32::max),
            ),
        }
    }
}

fn layers(animal: &Animal) -> Vec<(Shape, u32)> {
    let mut out = Vec::new();
    match animal.ears {
        Ears::Pointed => {
            out.push((
                Shape::Triangle([(24.0, 48.0), (22.0, 12.0), (50.0, 32.0)]),
                animal.ear,
            ));
            out.push((
                Shape::Triangle([(76.0, 48.0), (78.0, 12.0), (50.0, 32.0)]),
                animal.ear,
            ));
        }
        Ears::Round(r) => {
            out.push((Shape::circle(32.0, 30.0, r), animal.ear));
            out.push((Shape::circle(68.0, 30.0, r), animal.ear));
        }
        Ears::Long => {
            out.push((
                Shape::Ellipse {
                    x: 37.0,
                    y: 22.0,
                    rx: 7.5,
                    ry: 20.0,
                },
                animal.ear,
            ));
            out.push((
                Shape::Ellipse {
                    x: 63.0,
                    y: 22.0,
                    rx: 7.5,
                    ry: 20.0,
                },
                animal.ear,
            ));
        }
        Ears::Bulging => {
            out.push((Shape::circle(36.0, 34.0, 11.0), animal.ear));
            out.push((Shape::circle(64.0, 34.0, 11.0), animal.ear));
        }
    }
    out.push((Shape::circle(50.0, 56.0, 30.0), animal.face));
    out.push((
        Shape::Ellipse {
            x: 50.0,
            y: 68.0,
            rx: 15.0,
            ry: 11.0,
        },
        animal.snout,
    ));
    let (eye_y, eye_r) = match animal.ears {
        Ears::Bulging => (34.0, 4.5),
        _ => (52.0, 4.0),
    };
    out.push((Shape::circle(38.0, eye_y, eye_r), animal.eye));
    out.push((Shape::circle(62.0, eye_y, eye_r), animal.eye));
    out.push((
        Shape::Triangle([(44.0, 62.0), (56.0, 62.0), (50.0, 69.0)]),
        animal.nose,
    ));
    out
}

/// Built-in picture `index` (wrapping round), `SIZE` squared RGBA pixels.
pub fn render(index: usize) -> Vec<u8> {
    let animal = &ANIMALS[index % COUNT];
    paint(animal.background, &layers(animal))
}

/// The guest's picture: a grey figure.
pub fn render_guest() -> Vec<u8> {
    let figure = [
        (
            Shape::Ellipse {
                x: 50.0,
                y: 104.0,
                rx: 38.0,
                ry: 26.0,
            },
            GUEST_FIGURE,
        ),
        (Shape::circle(50.0, 46.0, 20.0), GUEST_FIGURE),
    ];
    paint(GUEST_BACKGROUND, &figure)
}

fn rgb(colour: u32) -> [f32; 3] {
    [
        ((colour >> 16) & 0xff) as f32,
        ((colour >> 8) & 0xff) as f32,
        (colour & 0xff) as f32,
    ]
}

fn paint(background: u32, shapes: &[(Shape, u32)]) -> Vec<u8> {
    let n = SIZE as usize;
    let mut pixels: Vec<[f32; 3]> = vec![rgb(background); n * n];
    let scale = 100.0 / SIZE as f32;
    let step = 1.0 / SAMPLES as f32;
    let share = 1.0 / (SAMPLES * SAMPLES) as f32;
    for &(shape, colour) in shapes {
        let colour = rgb(colour);
        let (l, t, r, b) = shape.bounds();
        let to_px = |v: f32| (v / scale).floor().clamp(0.0, (n - 1) as f32) as usize;
        for py in to_px(t)..=to_px(b) {
            for px in to_px(l)..=to_px(r) {
                let mut covered = 0.0;
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let x = (px as f32 + (sx as f32 + 0.5) * step) * scale;
                        let y = (py as f32 + (sy as f32 + 0.5) * step) * scale;
                        if shape.contains(x, y) {
                            covered += share;
                        }
                    }
                }
                if covered > 0.0 {
                    let p = &mut pixels[py * n + px];
                    for c in 0..3 {
                        p[c] += (colour[c] - p[c]) * covered;
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(n * n * 4);
    for p in pixels {
        out.extend([
            p[0].round() as u8,
            p[1].round() as u8,
            p[2].round() as u8,
            255,
        ]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pixels: &[u8], x: f32, y: f32) -> [u8; 3] {
        let n = SIZE as usize;
        let (px, py) = (
            (x / 100.0 * SIZE as f32) as usize,
            (y / 100.0 * SIZE as f32) as usize,
        );
        let i = (py * n + px) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    }

    #[test]
    fn a_cat_has_a_background_face_snout_and_eyes() {
        let cat = render(0);
        assert_eq!(cat.len(), (SIZE * SIZE * 4) as usize);
        assert_eq!(at(&cat, 2.0, 98.0), [0x1f, 0x4e, 0x6b]);
        assert_eq!(at(&cat, 50.0, 40.0), [0xf2, 0xb8, 0x72]);
        assert_eq!(at(&cat, 38.0, 52.0), [0x2a, 0x16, 0x08]);
        assert_eq!(at(&cat, 50.0, 75.0), [0xfb, 0xe6, 0xc4]);
        // An ear.
        assert_eq!(at(&cat, 26.0, 25.0), [0xf2, 0xb8, 0x72]);
        // Edges are blended, not jagged: some pixel is in between.
        assert!(cat.chunks(4).any(|p| p[0] != 0x1f
            && p[0] != 0xf2
            && p[0] != 0xfb
            && p[0] != 0x2a
            && p[0] != 0x5e));
    }

    #[test]
    fn every_picture_differs() {
        let all: Vec<Vec<u8>> = (0..COUNT).map(render).collect();
        for a in 0..COUNT {
            for b in a + 1..COUNT {
                assert_ne!(all[a], all[b], "{a} and {b}");
            }
        }
        assert_eq!(render(COUNT), all[0]);
        assert_eq!(at(&render_guest(), 50.0, 46.0), [0xc9, 0xd0, 0xd8]);
    }
}
