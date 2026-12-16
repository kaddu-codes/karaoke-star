//! The neon look (the Jukebox theme's, all optional): rainbow colours that
//! flow, the tube frame round the screen, the cabinet background, arches,
//! soft glows and rising bubbles. Also every theme's scene shapes. Drawn
//! from plain shapes; colours and sizes come from the theme (rule 7).

use crate::gpu::draw::{DrawList, Shape};
use crate::theme::{Cabinet, Frame, Rgba, SceneShape, Theme};

thread_local! {
    /// How far the rainbow has flowed this frame (0 to 1), set by the game
    /// loop: like `motion`'s clock, so screens needn't pass it along.
    static FLOW: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// The game loop, once a frame.
pub fn set_flow(flow: f32) {
    FLOW.with(|f| f.set(flow));
}

fn flow_now() -> f32 {
    FLOW.with(|f| f.get())
}

/// The line along the top of a bottom bar: the theme's colour, or a
/// rainbow if the theme says so.
pub fn bar_line(list: &mut DrawList, theme: &Theme, (x, y, w, h): (f32, f32, f32, f32)) {
    match &theme.rainbow {
        Some(rainbow) if rainbow.bar_top_line => {
            rainbow_bar(list, &rainbow.colors, (x, y, w, h), flow_now())
        }
        _ => {
            if let Some(line) = theme.ui.bar_top_line.0 {
                list.rect(x, y, w, h, &Shape::filled(line));
            }
        }
    }
}

/// The song's progress while singing: one colour, or a rainbow.
pub fn progress(list: &mut DrawList, theme: &Theme, (x, y, w, h): (f32, f32, f32, f32)) {
    match &theme.rainbow {
        // The rainbow is as wide as the screen; progress shows its start.
        Some(rainbow) if rainbow.progress => {
            let full = list.width;
            let pieces = (full / 8.0).ceil().max(1.0) as usize;
            let piece = full / pieces as f32;
            for k in 0..pieces {
                let at = x + k as f32 * piece;
                if at >= x + w {
                    break;
                }
                let width = (piece + 0.5).min(x + w - at);
                let u = (k as f32 + 0.5) / pieces as f32 / 2.0;
                let color = rainbow_at(&rainbow.colors, u + flow_now());
                list.rect(at, y, width, h, &Shape::filled(color));
            }
        }
        _ => list.rect(x, y, w, h, &Shape::filled(theme.sing.progress_fill)),
    }
}

/// The colour at `u` (0 to 1, wrapping) of a gradient through `colors`
/// that ends on its first again, so it has no seam. Pure.
pub fn rainbow_at(colors: &[Rgba], u: f32) -> Rgba {
    let Some(&first) = colors.first() else {
        return Rgba::TRANSPARENT;
    };
    let n = colors.len();
    let at = u.rem_euclid(1.0) * n as f32;
    let k = (at.floor() as usize).min(n - 1);
    let next = colors.get(k + 1).copied().unwrap_or(first);
    colors[k].mixed(next, at - k as f32)
}

/// How far the rainbow has flowed, as a share of its loop, `flow_s`
/// seconds of flowing in.
pub fn flow(theme: &Theme, flow_s: f64) -> f32 {
    theme.rainbow.as_ref().map_or(0.0, |r| {
        (flow_s / f64::from(r.seconds_per_loop.max(0.1))).fract() as f32
    })
}

/// A soft glow: `color` in the middle, fading smoothly to nothing about
/// `rx` across and `ry` down from it (a stretched circle).
pub fn soft_glow(list: &mut DrawList, (x, y): (f32, f32), (rx, ry): (f32, f32), color: Rgba) {
    // The shader's glow round a thin line fades as a Gaussian, gone at 1.5
    // times its radius.
    let r = rx.min(ry);
    let (dx, dy) = if rx > ry {
        (rx - ry, 0.0)
    } else {
        (0.0, ry - rx)
    };
    list.glowing_segment(
        (x - dx, y - dy),
        (x + dx, y + dy),
        0.1,
        Rgba::TRANSPARENT,
        (r / 1.5, color),
    );
}

/// Menus are drawn inside the frame's padding: the background reaches
/// out under it to the screen's edges.
pub fn ground(list: &mut DrawList, theme: &Theme) {
    let [top, right, bottom, left] = menu_padding(theme);
    let area = (
        -left,
        -top,
        list.width + left + right,
        list.height + top + bottom,
    );
    list.rect(
        area.0,
        area.1,
        area.2,
        area.3,
        &Shape::filled(theme.ui.ground),
    );
    if let Some(cabinet) = &theme.cabinet {
        draw_cabinet(list, cabinet, area);
    }
}

/// How far menus move in from the screen's edges, for the frame: top,
/// right, bottom, left.
pub fn menu_padding(theme: &Theme) -> [f32; 4] {
    theme.frame.as_ref().map_or([0.0; 4], |f| f.content_padding)
}

/// Slats and a warm glow from the top and the bottom edge, in `area`.
pub fn draw_cabinet(list: &mut DrawList, c: &Cabinet, (x, y, w, h): (f32, f32, f32, f32)) {
    soft_glow(
        list,
        (x + w / 2.0, y - 0.12 * h),
        (0.75 * w, 0.6 * h),
        c.glow_top,
    );
    soft_glow(
        list,
        (x + w / 2.0, y + 1.12 * h),
        (0.7 * w, 0.55 * h),
        c.glow_bottom,
    );
    if c.slat_width > 1.0 {
        let mut at = x;
        while at < x + w {
            list.rect(at, y, c.slat_line, h, &Shape::filled(c.slat));
            at += c.slat_width;
        }
    }
}

/// The neon frame: a tube along the left, top and right edges with
/// rounded top corners, running off the bottom. Its outer and inner glow,
/// the rainbow tube and a thin white core. The rainbow runs across the
/// screen (twice its width round) and flows left: `flow` 0 to 1.
pub fn draw_frame(list: &mut DrawList, theme: &Theme, frame: &Frame, flow: f32, alpha: f32) {
    let (w, h) = (list.width, list.height);
    let mid = frame.inset + frame.width / 2.0;
    let radius = (frame.radius - frame.width / 2.0).max(1.0);
    // The tube's middle line: a rounded rectangle reaching below the
    // screen.
    let bottom = h + frame.radius + frame.width;
    let ring = (
        w / 2.0,
        (mid + bottom) / 2.0,
        w / 2.0 - mid,
        (bottom - mid) / 2.0,
    );
    let (corner, far, near) = (mid + radius, 1e5, -1e5);
    let band = (frame.inset, frame.width);
    // Each piece: where it is, and what of its glow it keeps.
    let mut pieces = vec![
        ((0.0, 0.0, corner, corner), (near, near, corner, corner)),
        (
            (band.0, corner, band.1, h - corner),
            (near, corner, corner, far),
        ),
        (
            (w - corner, 0.0, corner, corner),
            (w - corner, near, far, corner),
        ),
        (
            (w - band.0 - band.1, corner, band.1, h - corner),
            (w - corner, corner, far, far),
        ),
    ];
    let top = w - 2.0 * corner;
    let count = (top / 80.0).ceil().max(1.0) as usize;
    for k in 0..count {
        let x0 = corner + top * k as f32 / count as f32;
        let x1 = corner + top * (k + 1) as f32 / count as f32;
        pieces.push(((x0, band.0, x1 - x0, band.1), (x0, near, x1, far)));
    }

    let colors = theme
        .rainbow
        .as_ref()
        .map(|r| r.colors.as_slice())
        .unwrap_or(&[]);
    let at = |x: f32| {
        if colors.is_empty() {
            frame.core.faded(alpha)
        } else {
            rainbow_at(colors, x / (2.0 * w) + flow).faded(alpha)
        }
    };
    let none = (Rgba::TRANSPARENT, Rgba::TRANSPARENT);
    let layers = [
        (
            frame.width,
            (frame.glow_outer_radius, frame.glow_outer.faded(alpha)),
            false,
        ),
        (
            frame.width,
            (frame.glow_inner_radius, frame.glow_inner.faded(alpha)),
            false,
        ),
        (frame.width, (0.0, Rgba::TRANSPARENT), true),
        (frame.core_width, (0.0, Rgba::TRANSPARENT), false),
    ];
    for (layer, (width, glow, rainbow)) in layers.into_iter().enumerate() {
        for &(area, keep) in &pieces {
            let colors = if rainbow {
                (at(area.0), at(area.0 + area.2))
            } else if layer == 3 {
                (frame.core.faded(alpha), frame.core.faded(alpha))
            } else {
                none
            };
            list.ring_piece(area, keep, ring, radius, width, colors, glow);
        }
    }
}

/// A horizontal rainbow line, as above a bottom bar or for progress:
/// `rect` filled with colours flowing along it.
pub fn rainbow_bar(
    list: &mut DrawList,
    colors: &[Rgba],
    (x, y, w, h): (f32, f32, f32, f32),
    flow: f32,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let pieces = (w / 8.0).ceil().max(1.0) as usize;
    let piece = w / pieces as f32;
    for k in 0..pieces {
        let u = (k as f32 + 0.5) / pieces as f32;
        // A little wider, so the pieces meet without gaps.
        list.rect(
            x + k as f32 * piece,
            y,
            piece + 0.5,
            h,
            &Shape::filled(rainbow_at(colors, u - flow)),
        );
    }
}

/// A bubble: a ring with a small highlight and a soft glow.
pub fn bubble(
    list: &mut DrawList,
    (x, y): (f32, f32),
    radius: f32,
    color: Rgba,
    glow: (f32, Rgba),
) {
    let d = 2.0 * radius;
    let ring = Shape::rounded(Rgba::TRANSPARENT, radius)
        .with_outline((radius * 0.25).clamp(1.5, 3.0), color);
    list.rect(x - radius, y - radius, d, d, &ring);
    let spot = radius * 0.3;
    let at = (x - radius * 0.35, y - radius * 0.35);
    list.rect(
        at.0 - spot / 2.0,
        at.1 - spot / 2.0,
        spot,
        spot,
        &Shape::rounded(color, spot / 2.0),
    );
    if glow.0 > 0.0 {
        list.glowing_segment(
            (x, y),
            (x, y),
            0.1,
            Rgba::TRANSPARENT,
            (glow.0 + radius, glow.1),
        );
    }
}

/// Where a rising bubble is, `t` seconds in: it rises `height` in `rise_s`
/// after `delay_s`, again and again, fading in and out (the design's
/// keyframes). Pure: rise (0 up to `height`) and opacity.
pub fn bubble_at(t: f64, rise_s: f32, delay_s: f32, height: f32) -> (f32, f32) {
    if rise_s <= 0.0 || t < f64::from(delay_s) {
        return (0.0, 0.0);
    }
    let q = ((t - f64::from(delay_s)) / f64::from(rise_s)).fract() as f32;
    let opacity = if q < 0.12 {
        0.9 * q / 0.12
    } else if q < 0.85 {
        0.9 - 0.2 * (q - 0.12) / 0.73
    } else {
        0.7 * (1.0 - q) / 0.15
    };
    (q * height, opacity)
}

/// The theme's scene, its 1280x720 placed at `origin`. Shapes reaching an
/// edge of the design reach the edge of the screen.
pub fn draw_scene(list: &mut DrawList, scene: &[SceneShape], (left, top): (f32, f32)) {
    let (width, height) = (list.width, list.height);
    // A coordinate at the design's edge moves out to the screen's.
    let fx = |x: f32| {
        let x = x + left;
        match x - left {
            d if d <= 0.0 => x.min(0.0),
            d if d >= 1280.0 => x.max(width),
            _ => x,
        }
    };
    let fy = |y: f32| {
        let y = y + top;
        match y - top {
            d if d <= 0.0 => y.min(0.0),
            d if d >= 720.0 => y.max(height),
            _ => y,
        }
    };
    for shape in scene {
        match shape {
            SceneShape::Rect { at, color } => {
                let [x, y, w, h] = *at;
                let (x0, y0) = (fx(x), fy(y));
                let (x1, y1) = (fx(x + w), fy(y + h));
                list.rect(x0, y0, x1 - x0, y1 - y0, &Shape::filled(*color));
            }
            SceneShape::Circle { at, color } => {
                let [cx, cy, r] = *at;
                let shape = Shape::rounded(*color, r);
                list.rect(cx + left - r, cy + top - r, 2.0 * r, 2.0 * r, &shape);
            }
            SceneShape::Polygon { points, color } => {
                // A fan from the first point: right for shapes that bulge.
                let p: Vec<(f32, f32)> = points.iter().map(|[x, y]| (x + left, y + top)).collect();
                for pair in p.windows(2).skip(1) {
                    list.triangle([p[0], pair[0], pair[1]], *color);
                }
            }
            SceneShape::Ridge {
                points,
                bottom,
                color,
            } => {
                let bottom = fy(*bottom);
                let mut p: Vec<(f32, f32)> =
                    points.iter().map(|[x, y]| (x + left, y + top)).collect();
                // Level on past the design's edges.
                if let (Some(&first), Some(&last)) = (p.first(), p.last()) {
                    if first.0 > 0.0 {
                        p.insert(0, (0.0, first.1));
                    }
                    if last.0 < width {
                        p.push((width, last.1));
                    }
                }
                for pair in p.windows(2) {
                    list.ridge(pair[0], pair[1], bottom, *color);
                }
            }
            SceneShape::Arch {
                centre,
                radii,
                colors,
                width,
                glow,
                core,
                core_width,
                opacity,
            } => {
                let (cx, cy) = (centre[0] + left, centre[1] + top);
                // The legs run down past the bottom edge.
                let screen_bottom = fy(760.0);
                let everywhere = (-1e5, -1e5, 1e5, 1e5);
                let none = (0.0, Rgba::TRANSPARENT);
                for (radius, color) in radii.iter().zip(colors) {
                    let r = *radius;
                    // Its rounded bottom out of sight below the screen.
                    let bottom = screen_bottom.max(cy) + r + 2.0 * width;
                    let ring = (cx, (cy - r + bottom) / 2.0, r, (bottom - cy + r) / 2.0);
                    let area = (
                        cx - r - width,
                        cy - r - width,
                        2.0 * (r + width),
                        screen_bottom - cy + r + 2.0 * width,
                    );
                    let clear = (Rgba::TRANSPARENT, Rgba::TRANSPARENT);
                    let halo = (*glow, color.faded(0.6 * opacity));
                    list.ring_piece(area, everywhere, ring, r, *width, clear, halo);
                    let tube = color.faded(*opacity);
                    list.ring_piece(area, everywhere, ring, r, *width, (tube, tube), none);
                    let core = core.faded(*opacity);
                    list.ring_piece(area, everywhere, ring, r, *core_width, (core, core), none);
                }
            }
            SceneShape::Window {
                centre,
                radius,
                color,
            } => {
                let (cx, cy, r) = (centre[0] + left, centre[1] + top, *radius);
                let bottom = fy(760.0);
                list.rect(cx - r, cy, 2.0 * r, bottom - cy, &Shape::filled(*color));
                list.rect(cx - r, cy - r, 2.0 * r, 2.0 * r, &Shape::rounded(*color, r));
            }
            SceneShape::Glow { at, color } => {
                let [x, y, rx, ry] = *at;
                soft_glow(list, (x + left, y + top), (rx, ry), *color);
            }
            SceneShape::Lines {
                lines,
                width: thick,
                color,
            } => {
                for [x0, y0, x1, y1] in lines {
                    list.segment((x0 + left, y0 + top), (x1 + left, y1 + top), *thick, *color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(r: f32, g: f32, b: f32) -> Rgba {
        Rgba { r, g, b, a: 1.0 }
    }

    #[test]
    fn the_rainbow_goes_round_without_a_seam() {
        let colors = [rgb(1.0, 0.0, 0.0), rgb(0.0, 1.0, 0.0)];
        assert_eq!(rainbow_at(&colors, 0.0), colors[0]);
        assert_eq!(rainbow_at(&colors, 0.5), colors[1]);
        let between = rainbow_at(&colors, 0.25);
        assert!((between.r - 0.5).abs() < 1e-6 && (between.g - 0.5).abs() < 1e-6);
        // Back to the first at the end, and round again.
        assert!((rainbow_at(&colors, 0.999).r - 1.0).abs() < 0.01);
        assert_eq!(rainbow_at(&colors, 1.5), colors[1]);
        assert_eq!(rainbow_at(&[], 0.3), Rgba::TRANSPARENT);
    }

    #[test]
    fn bubbles_rise_fade_and_come_again() {
        assert_eq!(bubble_at(0.5, 5.0, 1.0, 520.0), (0.0, 0.0));
        let (up, o) = bubble_at(1.0 + 2.5, 5.0, 1.0, 520.0);
        assert!((up - 260.0).abs() < 1e-3 && o > 0.7 && o < 0.9);
        let (up, _) = bubble_at(1.0 + 5.0 + 0.1, 5.0, 1.0, 520.0);
        assert!(up < 20.0);
    }
}
