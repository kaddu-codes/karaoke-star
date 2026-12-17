//! The built-in profile pictures: animals from Fluent Emoji (see
//! `assets/avatars/README.md`), each on a background colour from where it
//! lives, and the guest's grey figure. RGBA pixels that go to the GPU like
//! covers do. Pure.
//!
//! These colours belong to the pictures, like a cover's, not to the
//! interface, so they live here and not in the themes (rule 7).

/// Picture side in pixels: the same as a cover thumbnail.
pub const SIZE: u32 = crate::library::thumbs::THUMB_SIZE;
/// Samples per pixel side, for the guest's smooth edges.
const SAMPLES: u32 = 3;

struct Animal {
    /// A `SIZE` square PNG, the animal on a clear background.
    png: &'static [u8],
    background: u32,
}

/// The pictures new profiles get, in turn. A profile keeps its picture by
/// its number here, so add new animals at the end only.
const ANIMALS: [Animal; 18] = [
    // Cat: a cosy cushion.
    Animal {
        png: include_bytes!("../assets/avatars/cat.png"),
        background: 0x8a5a7a,
    },
    // Bear: pine forest.
    Animal {
        png: include_bytes!("../assets/avatars/bear.png"),
        background: 0x2a4a32,
    },
    // Rabbit: meadow.
    Animal {
        png: include_bytes!("../assets/avatars/rabbit.png"),
        background: 0x5f8a3f,
    },
    // Chicken: grass, deeper than the rabbit's meadow.
    Animal {
        png: include_bytes!("../assets/avatars/chicken.png"),
        background: 0x3f7a3a,
    },
    // Fox: woods at dusk.
    Animal {
        png: include_bytes!("../assets/avatars/fox.png"),
        background: 0x3a5a6b,
    },
    // Panda: bamboo.
    Animal {
        png: include_bytes!("../assets/avatars/panda.png"),
        background: 0x6a9a3a,
    },
    // Koala: eucalyptus.
    Animal {
        png: include_bytes!("../assets/avatars/koala.png"),
        background: 0x5f7d6a,
    },
    // Frog: a pond.
    Animal {
        png: include_bytes!("../assets/avatars/frog.png"),
        background: 0x24506b,
    },
    // Shrimp: the sea.
    Animal {
        png: include_bytes!("../assets/avatars/shrimp.png"),
        background: 0x1f5f8a,
    },
    // Fish: a lagoon.
    Animal {
        png: include_bytes!("../assets/avatars/fish.png"),
        background: 0x1c8a8a,
    },
    // Octopus: the deep sea.
    Animal {
        png: include_bytes!("../assets/avatars/octopus.png"),
        background: 0x1d3557,
    },
    // Dog: a sunny garden path.
    Animal {
        png: include_bytes!("../assets/avatars/dog.png"),
        background: 0xb0873f,
    },
    // Penguin: ice and snow.
    Animal {
        png: include_bytes!("../assets/avatars/penguin.png"),
        background: 0xa9cfe0,
    },
    // Owl: the night sky.
    Animal {
        png: include_bytes!("../assets/avatars/owl.png"),
        background: 0x2b2d5a,
    },
    // Crab: wet sand.
    Animal {
        png: include_bytes!("../assets/avatars/crab.png"),
        background: 0xa07a4a,
    },
    // Turtle: a sandy beach.
    Animal {
        png: include_bytes!("../assets/avatars/turtle.png"),
        background: 0xe0c48a,
    },
    // Hamster: warm bedding.
    Animal {
        png: include_bytes!("../assets/avatars/hamster.png"),
        background: 0xa65f6b,
    },
    // Unicorn: a dream.
    Animal {
        png: include_bytes!("../assets/avatars/unicorn.png"),
        background: 0x6b4f9a,
    },
];

pub const COUNT: usize = ANIMALS.len();

const GUEST_BACKGROUND: u32 = 0x5b6472;
const GUEST_FIGURE: u32 = 0xc9d0d8;

/// Built-in picture `index` (wrapping round), `SIZE` squared RGBA pixels.
/// Should its PNG not decode, just its background.
pub fn render(index: usize) -> Vec<u8> {
    let animal = &ANIMALS[index % COUNT];
    let background = rgb(animal.background);
    let n = (SIZE * SIZE) as usize;
    let art = image::load_from_memory_with_format(animal.png, image::ImageFormat::Png)
        .ok()
        .map(|picture| {
            picture
                .resize_exact(SIZE, SIZE, image::imageops::FilterType::Triangle)
                .to_rgba8()
        });
    let mut out = Vec::with_capacity(n * 4);
    match art {
        Some(art) => {
            for p in art.pixels() {
                let a = p[3] as f32 / 255.0;
                for c in 0..3 {
                    out.push((background[c] + (p[c] as f32 - background[c]) * a).round() as u8);
                }
                out.push(255);
            }
        }
        None => {
            for _ in 0..n {
                out.extend(background.map(|c| c as u8));
                out.push(255);
            }
        }
    }
    out
}

/// An ellipse on a 100 by 100 canvas: centre and radii.
#[derive(Debug, Clone, Copy)]
struct Ellipse {
    x: f32,
    y: f32,
    rx: f32,
    ry: f32,
}

impl Ellipse {
    fn contains(self, px: f32, py: f32) -> bool {
        let (dx, dy) = ((px - self.x) / self.rx, (py - self.y) / self.ry);
        dx * dx + dy * dy <= 1.0
    }
}

/// The guest's picture: a grey figure.
pub fn render_guest() -> Vec<u8> {
    let figure = [
        Ellipse {
            x: 50.0,
            y: 104.0,
            rx: 38.0,
            ry: 26.0,
        },
        Ellipse {
            x: 50.0,
            y: 46.0,
            rx: 20.0,
            ry: 20.0,
        },
    ];
    paint(GUEST_BACKGROUND, GUEST_FIGURE, &figure)
}

fn rgb(colour: u32) -> [f32; 3] {
    [
        ((colour >> 16) & 0xff) as f32,
        ((colour >> 8) & 0xff) as f32,
        (colour & 0xff) as f32,
    ]
}

fn paint(background: u32, colour: u32, shapes: &[Ellipse]) -> Vec<u8> {
    let n = SIZE as usize;
    let background = rgb(background);
    let colour = rgb(colour);
    let scale = 100.0 / SIZE as f32;
    let step = 1.0 / SAMPLES as f32;
    let share = 1.0 / (SAMPLES * SAMPLES) as f32;
    let mut out = Vec::with_capacity(n * n * 4);
    for py in 0..n {
        for px in 0..n {
            let mut covered = 0.0;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = (px as f32 + (sx as f32 + 0.5) * step) * scale;
                    let y = (py as f32 + (sy as f32 + 0.5) * step) * scale;
                    if shapes.iter().any(|s| s.contains(x, y)) {
                        covered += share;
                    }
                }
            }
            for c in 0..3 {
                out.push((background[c] + (colour[c] - background[c]) * covered).round() as u8);
            }
            out.push(255);
        }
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
    fn every_animal_decodes_to_its_background_with_the_animal_in_the_middle() {
        for (i, animal) in ANIMALS.iter().enumerate() {
            let png = image::load_from_memory_with_format(animal.png, image::ImageFormat::Png)
                .unwrap_or_else(|e| panic!("animal {i}: {e}"));
            assert_eq!((png.width(), png.height()), (SIZE, SIZE), "animal {i}");
            let pixels = render(i);
            assert_eq!(pixels.len(), (SIZE * SIZE * 4) as usize);
            let background = rgb(animal.background).map(|c| c as u8);
            // The corners are clear in the PNG, so they show the background.
            assert_eq!(at(&pixels, 1.0, 1.0), background, "animal {i}");
            assert_eq!(at(&pixels, 98.0, 98.0), background, "animal {i}");
            // Somewhere in the middle there is animal.
            let animal_shows =
                (30..70).any(|y| (30..70).any(|x| at(&pixels, x as f32, y as f32) != background));
            assert!(animal_shows, "animal {i}");
        }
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
    }

    #[test]
    fn every_background_differs() {
        let backgrounds: Vec<u32> = ANIMALS.iter().map(|a| a.background).collect();
        for (a, first) in backgrounds.iter().enumerate() {
            for (b, second) in backgrounds.iter().enumerate().skip(a + 1) {
                assert_ne!(first, second, "{a} and {b}");
            }
        }
    }

    #[test]
    fn the_guest_is_a_grey_figure() {
        let guest = render_guest();
        assert_eq!(at(&guest, 50.0, 46.0), [0xc9, 0xd0, 0xd8]);
        assert_eq!(at(&guest, 2.0, 2.0), [0x5b, 0x64, 0x72]);
    }
}
