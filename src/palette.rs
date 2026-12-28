//! The visualiser's colours from a song's cover. SPEC section 5,
//! "Visualiser". Pure: pixels in, colours out.
//!
//! It counts how much of the cover has each hue, vivid pixels for more, and
//! how much is white, grey and black. The strongest that are clearly
//! different become the light. Black can't shine: it is the ground the
//! light falls on. Nothing is added that the cover doesn't have, except
//! paler and deeper shades of it.

use crate::theme::Rgba;

/// What a cover gives the visualiser.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// The strongest first.
    pub colors: [Rgba; 3],
    pub ground: Rgba,
}

/// Hues are counted in steps of 10 degrees.
const BINS: usize = 36;
const DEGREES: f32 = 360.0 / BINS as f32;
/// Pixels less vivid than this are white, grey or black: by how bright they
/// are, black up to the first and white from the second.
const PLAIN: f32 = 0.12;
const BLACK: f32 = 0.25;
const WHITE: f32 = 0.72;
/// How much a white and a grey pixel count beside a pure bright colour's 1.
const WHITE_COUNTS: f32 = 0.25;
const GREY_COUNTS: f32 = 0.12;
/// Less than this share of the strongest is only a detail.
const LEAST_SHARE: f32 = 0.06;
/// White and grey need this share of the cover: every photo has a little.
const LEAST_PLAIN: f32 = 0.12;
/// With this share of black, the ground is black.
const LEAST_BLACK: f32 = 0.2;
/// Two hues closer than this look the same.
const APART: f32 = 40.0;
/// Gold means golden notes (rule 8): hues in here move out of it, to orange,
/// or to lime from the lemon end.
const GOLD: (f32, f32) = (30.0, 68.0);
const LEMON: f32 = 58.0;

/// White, grey and a darker grey as light. White isn't full, to leave the
/// lyrics the brightest.
const TONES: [f32; 3] = [0.75, 0.42, 0.22];
/// The ground's brightness beside the strongest colour's, and black.
const GROUND: f32 = 0.07;
const BLACK_GROUND: f32 = 0.012;

#[derive(Clone, Copy, PartialEq)]
enum Found {
    Hue(f32),
    /// One of `TONES`.
    Tone(usize),
}

/// The colours of a cover (RGBA, 8 bits each); `None` without any pixels.
pub fn of_cover(rgba: &[u8]) -> Option<Palette> {
    let pixels = rgba.as_chunks::<4>().0;
    if pixels.is_empty() {
        return None;
    }
    let one = 1.0 / pixels.len() as f32;
    let mut bins = [0.0f32; BINS];
    let (mut white, mut grey, mut black) = (0.0, 0.0, 0.0);
    for [r, g, b, _] in pixels {
        let (hue, vivid) = hue_of(*r, *g, *b);
        let bright = f32::from(*r.max(g).max(b)) / 255.0;
        if vivid >= PLAIN {
            // Squared: a little bright blue says more than much skin.
            bins[(hue / DEGREES) as usize % BINS] += vivid * vivid * one;
        } else if bright < BLACK {
            black += one;
        } else if bright < WHITE {
            grey += one;
        } else {
            white += one;
        }
    }

    // Everything the cover has, the strongest first. A hue's neighbours
    // count too, so one on a border isn't split.
    let mut all: Vec<(f32, Found)> = (0..BINS)
        .map(|i| {
            let beside = bins[(i + 1) % BINS] + bins[(i + BINS - 1) % BINS];
            let hue = off_gold((i as f32 + 0.5) * DEGREES);
            (bins[i] + 0.5 * beside, Found::Hue(hue))
        })
        .collect();
    if white >= LEAST_PLAIN {
        all.push((white * WHITE_COUNTS, Found::Tone(0)));
    }
    if grey >= LEAST_PLAIN {
        all.push((grey * GREY_COUNTS, Found::Tone(1)));
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let strongest = all[0].0;

    let mut found: Vec<Found> = Vec::new();
    for (strength, new) in all {
        let differs = found.iter().all(|&old| match (old, new) {
            (Found::Hue(a), Found::Hue(b)) => distance(a, b) >= APART,
            _ => true,
        });
        if found.len() < 3 && strength > 0.0 && strength >= LEAST_SHARE * strongest && differs {
            found.push(new);
        }
    }
    let mut colors: Vec<Rgba> = found
        .iter()
        .map(|f| match *f {
            Found::Hue(hue) => light(hue),
            Found::Tone(i) => tone(TONES[i]),
        })
        .collect();
    // Too few: shades of the strongest colour, or the other greys.
    match found.first() {
        Some(Found::Hue(hue)) => {
            let color = light(*hue);
            colors.push(color.mixed(tone(TONES[0]), 0.5));
            colors.push(color.mixed(tone(0.0), 0.5));
        }
        _ => {
            for (i, &level) in TONES.iter().enumerate() {
                if !found.contains(&Found::Tone(i)) {
                    colors.push(tone(level));
                }
            }
        }
    }
    let ground = if black >= LEAST_BLACK {
        tone(BLACK_GROUND)
    } else {
        Rgba {
            a: 1.0,
            ..colors[0].mixed(tone(0.0), 1.0 - GROUND)
        }
    };
    Some(Palette {
        // Never fewer: each case above adds what is missing from three.
        colors: [colors[0], colors[1], colors[2]],
        ground,
    })
}

fn tone(level: f32) -> Rgba {
    Rgba {
        r: level,
        g: level,
        b: level,
        a: 1.0,
    }
}

/// A pixel's hue in degrees, and how vivid it is: 0 for grey, 1 for a pure
/// bright colour.
fn hue_of(r: u8, g: u8, b: u8) -> (f32, f32) {
    let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.0);
    let most = r.max(g).max(b);
    let vivid = most - r.min(g).min(b);
    if vivid <= 0.0 {
        return (0.0, 0.0);
    }
    let sixth = if most == r {
        (g - b) / vivid
    } else if most == g {
        (b - r) / vivid + 2.0
    } else {
        (r - g) / vivid + 4.0
    };
    ((sixth * 60.0).rem_euclid(360.0), vivid)
}

fn distance(a: f32, b: f32) -> f32 {
    let apart = (a - b).rem_euclid(360.0);
    apart.min(360.0 - apart)
}

fn off_gold(hue: f32) -> f32 {
    let (from, to) = GOLD;
    if hue <= from || hue >= to {
        hue
    } else if hue < LEMON {
        from - 8.0
    } else {
        to + 8.0
    }
}

/// A vivid colour of this hue, about as bright to the eye as the others.
fn light(hue: f32) -> Rgba {
    const LEAST: f32 = 0.18;
    const BRIGHTEST: f32 = 0.55;
    let part = |shift: f32| {
        let k = (shift + hue / 60.0).rem_euclid(6.0);
        1.0 - (1.0 - LEAST) * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    let (r, g, b) = (part(5.0), part(3.0), part(1.0));
    let seen = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let scale = (BRIGHTEST / seen).min(1.0);
    Rgba {
        r: r * scale,
        g: g * scale,
        b: b * scale,
        a: 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cover with this many pixels of each colour.
    fn cover(parts: &[(usize, [u8; 3])]) -> Vec<u8> {
        let pixel = |c: &[u8; 3]| [c[0], c[1], c[2], 255];
        parts
            .iter()
            .flat_map(|(n, c)| std::iter::repeat_n(pixel(c), *n))
            .flatten()
            .collect()
    }

    fn found(parts: &[(usize, [u8; 3])]) -> Palette {
        of_cover(&cover(parts)).expect("a cover")
    }

    fn hue(c: Rgba) -> f32 {
        let byte = |c: f32| (c * 255.0).round() as u8;
        hue_of(byte(c.r), byte(c.g), byte(c.b)).0
    }

    #[test]
    fn takes_the_covers_strongest_colours_first() {
        let p = found(&[
            (50, [20, 20, 20]),
            (30, [30, 60, 220]),
            (20, [200, 30, 40]),
            (12, [20, 180, 60]),
        ]);
        for (color, wanted) in p.colors.iter().zip([231.0, 355.0, 135.0]) {
            assert!(distance(hue(*color), wanted) < 12.0, "{color:?} {wanted}");
        }
        // Its black is the ground.
        assert_eq!(p.ground, tone(BLACK_GROUND));
    }

    #[test]
    fn black_and_white_covers_stay_that() {
        for parts in [
            vec![(50, [0, 0, 0]), (50, [255, 255, 255])],
            vec![(100, [255, 255, 255])],
            vec![(100, [128, 128, 128])],
            vec![(100, [0, 0, 0])],
        ] {
            let p = found(&parts);
            for c in p.colors.iter().chain([&p.ground]) {
                assert!(c.r == c.g && c.g == c.b, "{parts:?}: {c:?}");
            }
            let [a, b, c] = p.colors.map(|c| c.r);
            assert!(a != b && b != c && a != c && a.min(b).min(c) > 0.2);
        }
        let white = found(&[(100, [255, 255, 255])]);
        assert_eq!(white.colors[0], tone(TONES[0]));
    }

    #[test]
    fn white_stands_beside_a_colour() {
        let p = found(&[(40, [220, 20, 30]), (50, [250, 250, 250]), (10, [0, 0, 0])]);
        assert!(distance(hue(p.colors[0]), 357.0) < 8.0);
        assert_eq!(p.colors[1], tone(TONES[0]));
    }

    #[test]
    fn one_colour_gives_its_own_shades() {
        let p = found(&[(100, [200, 20, 160])]);
        for c in p.colors {
            assert!(distance(hue(c), 313.0) < 8.0, "{c:?}");
        }
        assert!(p.colors[1].g > p.colors[0].g && p.colors[2].r < p.colors[0].r);
    }

    #[test]
    fn never_gold_and_never_too_bright_a_ground() {
        for degrees in 0..360 {
            let c = light(degrees as f32);
            let byte = |c: f32| (c * 255.0) as u8;
            let p = found(&[(100, [byte(c.r), byte(c.g), byte(c.b)])]);
            for c in p.colors {
                let h = hue(c).round();
                assert!(h <= GOLD.0 || h >= GOLD.1, "{degrees}: gold {h}");
            }
            assert!(p.ground.r.max(p.ground.g).max(p.ground.b) < 0.08);
        }
    }

    #[test]
    fn no_pixels_no_colours() {
        assert_eq!(of_cover(&[]), None);
    }
}
