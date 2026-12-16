//! Drawing the shared widgets. Each takes the rect the screen laid out and
//! whether it has focus; text comes laid out (`TextBlock`), so screens lay
//! text out once and not every frame.

use super::Rect;
use crate::gpu::draw::{DrawList, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::theme::{Rgba, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// The one main thing to do: "Sing", "Back to songs".
    Primary,
    /// Beside a primary button, in footers.
    Secondary,
    /// Inside a page: "Reset section", "Look for new songs".
    Plain,
}

/// The ring around whatever has focus, `radius` being the element's own.
pub fn focus_ring(list: &mut DrawList, theme: &Theme, rect: Rect, radius: f32, alpha: f32) {
    let w = &theme.widgets;
    let out = w.focus_offset + w.focus_width;
    let ring = rect.grown(out);
    let shape = Shape::rounded(Rgba::TRANSPARENT, radius + out)
        .with_outline(w.focus_width, w.focus.faded(alpha));
    list.rect(ring.x, ring.y, ring.w, ring.h, &shape);
}

/// Text centred in `rect`.
pub fn centred(list: &mut DrawList, text: &mut Text, block: &TextBlock, rect: Rect, ink: Rgba) {
    let x = rect.x + (rect.w - block.width) / 2.0;
    let y = rect.y + (rect.h - block.height) / 2.0;
    text.draw(list, block, x, y, |_| ink);
}

/// Text at `x`, centred vertically in `rect`.
fn left(list: &mut DrawList, text: &mut Text, block: &TextBlock, x: f32, rect: Rect, ink: Rgba) {
    let y = rect.y + (rect.h - block.height) / 2.0;
    text.draw(list, block, x, y, |_| ink);
}

/// `words` laid out no wider than `max_width`, cut short with "…" if
/// needed (titles under covers).
pub fn fitted(text: &mut Text, words: &str, style: TextStyle, max_width: f32) -> TextBlock {
    let whole = text.layout(words, style);
    if whole.width <= max_width {
        return whole;
    }
    let chars: Vec<char> = words.chars().collect();
    let shortened = |n: usize| {
        let mut s: String = chars[..n].iter().collect();
        s.truncate(s.trim_end().len());
        s.push('…');
        s
    };
    // The longest start that fits, found by halving.
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if text.layout(&shortened(mid), style).width <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    text.layout(&shortened(lo), style)
}

/// The style the text inside a key cap is laid out in.
pub fn key_style(theme: &Theme) -> TextStyle {
    let w = &theme.widgets;
    TextStyle::new(w.key_size, w.key_weight).with_line_height(w.key_height)
}

/// How wide a key cap is around its text.
pub fn key_cap_width(theme: &Theme, key: &TextBlock) -> f32 {
    let w = &theme.widgets;
    (key.width + 2.0 * w.key_padding).max(w.key_height)
}

/// Where a key cap sits, for its colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOn {
    /// The hint bar, a dark key or button: the hint bar's colours.
    Plain,
    /// A button in the accent colour (Sing, Start, Done): turned round,
    /// the button's text colour with the letter in the accent, so it
    /// shows on a light button too.
    Accent,
}

/// A controller button or key, as in the hint bar, starting at `x` and
/// centred on `mid`. Returns its width. `alpha` fades it with its element.
pub fn key_cap(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    key: &TextBlock,
    (x, mid, on): (f32, f32, KeyOn),
    alpha: f32,
) -> f32 {
    let w = &theme.widgets;
    let (fill, ink) = match on {
        KeyOn::Plain => (w.key, w.key_text),
        KeyOn::Accent => (theme.ui.accent_text, theme.ui.accent),
    };
    let cap = key_cap_width(theme, key);
    let shape = Shape::rounded(fill.faded(alpha), w.key_height / 2.0);
    list.rect(x, mid - w.key_height / 2.0, cap, w.key_height, &shape);
    let ink = ink.faded(alpha);
    text.draw(
        list,
        key,
        x + (cap - key.width) / 2.0,
        mid - key.height / 2.0,
        |_| ink,
    );
    cap
}

/// The style a button's label is laid out in.
pub fn button_style(theme: &Theme, kind: ButtonKind) -> TextStyle {
    let w = &theme.widgets;
    match kind {
        ButtonKind::Primary => TextStyle::new(w.primary_size, w.primary_weight),
        ButtonKind::Secondary | ButtonKind::Plain => {
            TextStyle::new(w.control_size, w.control_weight)
        }
    }
}

/// How wide a button is around its label.
pub fn button_width(theme: &Theme, label: &TextBlock, kind: ButtonKind) -> f32 {
    let w = &theme.widgets;
    let padding = match kind {
        ButtonKind::Primary => w.primary_padding,
        ButtonKind::Secondary | ButtonKind::Plain => w.control_padding,
    };
    label.width + 2.0 * padding
}

/// `alpha` fades a button that doesn't work yet.
#[allow(clippy::too_many_arguments)]
pub fn button(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    rect: Rect,
    label: &TextBlock,
    kind: ButtonKind,
    focused: bool,
    alpha: f32,
) {
    let ui = &theme.ui;
    let (fill, ink, radius) = match kind {
        ButtonKind::Primary => (ui.accent, ui.accent_text, ui.button_radius),
        ButtonKind::Secondary => (ui.chip, ui.text, ui.button_radius),
        ButtonKind::Plain => (ui.chip, ui.text, theme.widgets.control_radius),
    };
    let radius = radius.min(rect.h / 2.0);
    if focused {
        focus_ring(list, theme, rect, radius, alpha);
    }
    list.rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        &Shape::rounded(fill.faded(alpha), radius),
    );
    centred(list, text, label, rect, ink.faded(alpha));
}

/// The room a button's key cap takes beside its label.
pub fn key_room(theme: &Theme, key: Option<&TextBlock>) -> f32 {
    key.map_or(0.0, |k| {
        key_cap_width(theme, k) + theme.widgets.hint_inner_gap
    })
}

/// A button whose own controller button shows before its label: "(Y)
/// Surprise me". Its width is `button_width` plus `key_room`.
#[allow(clippy::too_many_arguments)]
pub fn keyed_button(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    rect: Rect,
    (label, key): (&TextBlock, Option<&TextBlock>),
    kind: ButtonKind,
    focused: bool,
    alpha: f32,
) {
    let Some(key) = key else {
        button(list, text, theme, rect, label, kind, focused, alpha);
        return;
    };
    let ui = &theme.ui;
    let (fill, ink, radius) = match kind {
        ButtonKind::Primary => (ui.accent, ui.accent_text, ui.button_radius),
        ButtonKind::Secondary => (ui.chip, ui.text, ui.button_radius),
        ButtonKind::Plain => (ui.chip, ui.text, theme.widgets.control_radius),
    };
    let radius = radius.min(rect.h / 2.0);
    if focused {
        focus_ring(list, theme, rect, radius, alpha);
    }
    list.rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        &Shape::rounded(fill.faded(alpha), radius),
    );
    let room = key_room(theme, Some(key));
    let x = rect.x + (rect.w - room - label.width) / 2.0;
    let mid = rect.y + rect.h / 2.0;
    let on = match kind {
        ButtonKind::Primary => KeyOn::Accent,
        ButtonKind::Secondary | ButtonKind::Plain => KeyOn::Plain,
    };
    key_cap(list, text, theme, key, (x, mid, on), alpha);
    left(list, text, label, x + room, rect, ink.faded(alpha));
}

/// One entry of a side navigation: filled when it is the section shown.
pub fn nav_item(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    rect: Rect,
    label: &TextBlock,
    (selected, focused): (bool, bool),
) {
    let ui = &theme.ui;
    let w = &theme.widgets;
    if focused {
        focus_ring(list, theme, rect, w.nav_radius, 1.0);
    }
    let ink = if selected {
        let fill = Shape::rounded(ui.accent, w.nav_radius);
        list.rect(rect.x, rect.y, rect.w, rect.h, &fill);
        ui.accent_text
    } else {
        ui.text
    };
    left(list, text, label, rect.x + w.nav_inset, rect, ink);
}

/// The widths of a segmented control's options: each its label plus an
/// equal share of the room left. Pure.
pub fn segment_widths(room: f32, labels: &[f32]) -> Vec<f32> {
    let n = labels.len().max(1) as f32;
    let spare = (room - labels.iter().sum::<f32>()) / n;
    labels.iter().map(|w| w + spare).collect()
}

/// A row of options, one chosen. Left and Right change it.
pub fn segmented(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    rect: Rect,
    labels: &[TextBlock],
    (selected, focused): (usize, bool),
) {
    let ui = &theme.ui;
    let w = &theme.widgets;
    if focused {
        focus_ring(list, theme, rect, w.control_radius, 1.0);
    }
    let well = Shape::rounded(ui.well, w.control_radius);
    list.rect(rect.x, rect.y, rect.w, rect.h, &well);
    let gaps = w.segment_gap * labels.len().saturating_sub(1) as f32;
    let room = rect.w - 2.0 * w.segment_padding - gaps;
    let widths = segment_widths(room, &labels.iter().map(|l| l.width).collect::<Vec<_>>());
    let mut x = rect.x + w.segment_padding;
    let inner_h = rect.h - 2.0 * w.segment_padding;
    for (i, (label, width)) in labels.iter().zip(widths).enumerate() {
        let option = Rect::new(x, rect.y + w.segment_padding, width, inner_h);
        let ink = if i == selected {
            let fill = Shape::rounded(ui.accent, w.segment_radius);
            list.rect(option.x, option.y, option.w, option.h, &fill);
            ui.accent_text
        } else {
            ui.text
        };
        centred(list, text, label, option, ink);
        x += width + w.segment_gap;
    }
}

/// On or off. `rect` is the switch itself; Confirm toggles it.
pub fn switch(list: &mut DrawList, theme: &Theme, rect: Rect, on: bool, focused: bool) {
    let ui = &theme.ui;
    let w = &theme.widgets;
    let radius = rect.h / 2.0;
    if focused {
        focus_ring(list, theme, rect, radius, 1.0);
    }
    let (track, knob) = if on {
        (ui.accent, ui.accent_text)
    } else {
        (w.switch_off, w.switch_knob_off)
    };
    list.rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        &Shape::rounded(track, radius),
    );
    let inset = (rect.h - w.switch_knob) / 2.0;
    let x = if on {
        rect.x + rect.w - inset - w.switch_knob
    } else {
        rect.x + inset
    };
    let knob_shape = Shape::rounded(knob, w.switch_knob / 2.0);
    list.rect(x, rect.y + inset, w.switch_knob, w.switch_knob, &knob_shape);
}

/// A value along a track, with its text on the right. `fraction` is 0 to 1.
pub fn slider(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    rect: Rect,
    (fraction, value): (f32, &TextBlock),
    focused: bool,
) {
    let ui = &theme.ui;
    let w = &theme.widgets;
    if focused {
        focus_ring(list, theme, rect, w.control_radius, 1.0);
    }
    let track_w = rect.w - w.value_width - w.value_gap - w.slider_knob;
    let track_x = rect.x + w.slider_knob / 2.0;
    let mid = rect.y + rect.h / 2.0;
    let track_y = mid - w.slider_track / 2.0;
    let round = w.slider_track / 2.0;
    list.rect(
        track_x,
        track_y,
        track_w,
        w.slider_track,
        &Shape::rounded(ui.well, round),
    );
    let filled = track_w * fraction.clamp(0.0, 1.0);
    list.rect(
        track_x,
        track_y,
        filled,
        w.slider_track,
        &Shape::rounded(ui.accent, round),
    );
    let knob = Shape::rounded(ui.accent, w.slider_knob / 2.0);
    list.rect(
        track_x + filled - w.slider_knob / 2.0,
        mid - w.slider_knob / 2.0,
        w.slider_knob,
        w.slider_knob,
        &knob,
    );
    let value_x = rect.x + rect.w - value.width;
    left(list, text, value, value_x, rect, ui.text);
}

/// A row's title and help, without the rule under it: for rows grouped on
/// a card.
pub fn row_text(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    rect: Rect,
    (title, help): (&TextBlock, Option<&TextBlock>),
) {
    let ui = &theme.ui;
    let height = title.height + help.map_or(0.0, |h| h.height);
    let y = rect.y + (rect.h - height) / 2.0;
    text.draw(list, title, rect.x, y, |_| ui.text);
    if let Some(help) = help {
        text.draw(list, help, rect.x, y + title.height, |_| ui.text_soft);
    }
}

/// A settings row: its title and help on the left, a line under it. The
/// control on the right is drawn by the caller.
pub fn row(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    rect: Rect,
    (title, help): (&TextBlock, Option<&TextBlock>),
) {
    row_text(list, text, theme, rect, (title, help));
    let ui = &theme.ui;
    list.rect(
        rect.x,
        rect.y + rect.h - 1.0,
        rect.w,
        1.0,
        &Shape::filled(ui.rule),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_with_an_ellipsis() {
        let mut text = Text::built_in_only();
        let style = TextStyle::new(16.0, 600);
        let short = fitted(&mut text, "Hi", style, 200.0);
        assert!(short.width < 30.0);
        let long = "Home Before Snow Falls On The Quiet Town Tonight";
        let cut = fitted(&mut text, long, style, 140.0);
        assert!(cut.width <= 140.0, "{}", cut.width);
        assert!(cut.width > 100.0, "uses the room: {}", cut.width);
    }

    #[test]
    fn options_share_the_spare_room_evenly() {
        let widths = segment_widths(300.0, &[40.0, 80.0, 60.0]);
        assert_eq!(widths, vec![80.0, 120.0, 100.0]);
        assert!((widths.iter().sum::<f32>() - 300.0).abs() < 1e-3);
    }
}
