//! Settings › Profiles › Picture: a grid of every picture a profile can
//! have, the animals then the singer's own, to pick one at a glance. It
//! opens on the profile's picture; A picks, B leaves it as it was.

use crate::gpu::draw::{DrawList, Shape};
use crate::gpu::text::{Text, TextStyle};
use crate::input::Action;
use crate::library::thumbs::Picture;
use crate::screens::covers::Covers;
use crate::store::records::Avatar;
use crate::theme::Theme;
use crate::ui::Rect;
use crate::ui::motion::{self, Appear};
use crate::ui::text_cache::TextCache;
use crate::ui::widgets;

/// What the grid wants after a press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridEvent {
    Stay,
    Cancel,
    /// The index into the choices picked.
    Picked(usize),
}

pub struct PictureGrid {
    title: String,
    /// Each picture and its name.
    choices: Vec<(Avatar, String)>,
    focused: usize,
    /// The first row shown, when there are more rows than fit.
    top_row: usize,
    cache: TextCache,
    appear: Appear,
    /// Where each picture shown was drawn, for pointing.
    tiles: Vec<(usize, Rect)>,
}

impl PictureGrid {
    /// Focus starts on `current`, the profile's picture.
    pub fn new(title: &str, choices: Vec<(Avatar, String)>, current: usize, theme: &Theme) -> Self {
        let mut grid = PictureGrid {
            title: title.to_owned(),
            focused: current.min(choices.len().saturating_sub(1)),
            choices,
            top_row: 0,
            cache: TextCache::default(),
            appear: Appear::starting(),
            tiles: Vec::new(),
        };
        grid.scroll_to_focus(theme);
        grid
    }

    pub fn focused(&self) -> usize {
        self.focused
    }

    pub fn handle(&mut self, action: Action, theme: &Theme) -> GridEvent {
        let n = self.choices.len();
        if n == 0 {
            return GridEvent::Cancel;
        }
        let columns = columns(theme);
        let at = self.focused;
        self.focused = match action {
            Action::Confirm => return GridEvent::Picked(at),
            Action::Back | Action::Pause => return GridEvent::Cancel,
            // Left and Right run on through the rows, like reading.
            Action::Left => at.saturating_sub(1),
            Action::Right => (at + 1).min(n - 1),
            Action::Up => at.checked_sub(columns).unwrap_or(at),
            // Down from above a gap in the last row goes to its end.
            Action::Down if at / columns < (n - 1) / columns => (at + columns).min(n - 1),
            _ => at,
        };
        self.scroll_to_focus(theme);
        GridEvent::Stay
    }

    /// A pointer at `at`: the picture under it takes focus. Returns what a
    /// click there presses.
    pub fn point(&mut self, at: (f32, f32)) -> Vec<Action> {
        match crate::ui::hit(&self.tiles, at) {
            Some(i) => {
                self.focused = i;
                vec![Action::Confirm]
            }
            None => Vec::new(),
        }
    }

    fn scroll_to_focus(&mut self, theme: &Theme) {
        let rows = visible_rows(theme);
        let row = self.focused / columns(theme);
        if row < self.top_row {
            self.top_row = row;
        } else if row >= self.top_row + rows {
            self.top_row = row + 1 - rows;
        }
    }

    /// Dims the screen and draws the grid in the middle of `area`.
    pub fn draw(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        theme: &Theme,
        covers: &mut Covers,
        area: (f32, f32),
    ) {
        let l = &theme.lineup;
        let w = &theme.widgets;
        let ui = &theme.ui;
        let columns = columns(theme);
        let rows_shown = visible_rows(theme).min(self.row_count(theme).max(1));
        let grid_w = columns as f32 * w.picker_tile + (columns as f32 - 1.0) * w.picker_gap;
        let grid_h = rows_shown as f32 * w.picker_tile + (rows_shown as f32 - 1.0) * w.picker_gap;
        let title_h = (l.dialog_title_size * 1.3).ceil();
        let name_h = (l.dialog_help_size * 1.4).ceil();
        let d = Rect::new(0.0, 0.0, grid_w + 2.0 * l.dialog_padding, 0.0);
        let h = 2.0 * l.dialog_padding + title_h + l.field_gap + grid_h + l.field_gap + name_h;
        let d = Rect::new((area.0 - d.w) / 2.0, (area.1 - h) / 2.0, d.w, h);

        let dim = l.dim.faded(self.appear.amount(w.motion_in));
        list.rect(0.0, 0.0, list.width, area.1, &Shape::filled(dim));
        let mark = list.mark();
        list.rect(d.x, d.y, d.w, d.h, &Shape::rounded(ui.card, ui.card_radius));
        let x = d.x + l.dialog_padding;
        let mut y = d.y + l.dialog_padding;
        let title = self.cache.get(
            text,
            &self.title,
            TextStyle::new(l.dialog_title_size, l.title_weight),
        );
        text.draw(list, title, x, y, |_| ui.text);
        y += title_h + l.field_gap;

        let mut uploads = Vec::new();
        let first = self.top_row * columns;
        let last = (first + rows_shown * columns).min(self.choices.len());
        self.tiles.clear();
        for i in first..last {
            let (col, row) = (i % columns, i / columns - self.top_row);
            let tile = Rect::new(
                x + col as f32 * (w.picker_tile + w.picker_gap),
                y + row as f32 * (w.picker_tile + w.picker_gap),
                w.picker_tile,
                w.picker_tile,
            );
            self.tiles.push((i, tile));
            if i == self.focused {
                widgets::focus_ring(list, theme, tile, w.picker_radius, 1.0);
            }
            list.rect(
                tile.x,
                tile.y,
                tile.w,
                tile.h,
                &Shape::rounded(l.fill, w.picker_radius),
            );
            let picture = Picture::of(&self.choices[i].0);
            if let Some(slot) = covers.slot(&picture, &mut uploads) {
                list.cover((tile.x, tile.y, tile.w, tile.h), slot, w.picker_radius, 1.0);
            }
        }
        list.cover_uploads.extend(uploads);
        y += grid_h + l.field_gap;

        // The focused picture's name, under the grid.
        if let Some((_, name)) = self.choices.get(self.focused) {
            let block = self.cache.get(
                text,
                name,
                TextStyle::new(l.dialog_help_size, l.note_weight),
            );
            text.draw(list, block, d.x + (d.w - block.width) / 2.0, y, |_| {
                ui.text_soft
            });
        }
        motion::come_in(list, mark, &self.appear, theme);
    }

    fn row_count(&self, theme: &Theme) -> usize {
        self.choices.len().div_ceil(columns(theme))
    }
}

fn columns(theme: &Theme) -> usize {
    (theme.widgets.picker_columns as usize).max(1)
}

fn visible_rows(theme: &Theme) -> usize {
    (theme.widgets.picker_rows as usize).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(n: usize, current: usize, theme: &Theme) -> PictureGrid {
        let choices = (0..n)
            .map(|i| (Avatar::Builtin(i), format!("{i}")))
            .collect();
        PictureGrid::new("Picture", choices, current, theme)
    }

    #[test]
    fn moves_through_the_grid_and_picks_or_cancels() {
        let theme = Theme::clean();
        let columns = columns(&theme);
        // Twenty pictures: the last row is short.
        let mut g = grid(20, 3, &theme);
        assert_eq!(g.focused(), 3);
        g.handle(Action::Down, &theme);
        assert_eq!(g.focused(), 3 + columns);
        g.handle(Action::Up, &theme);
        g.handle(Action::Up, &theme);
        assert_eq!(g.focused(), 3, "the top row stays");
        g.handle(Action::Left, &theme);
        assert_eq!(g.focused(), 2);
        // Right at a row's end goes on to the next row.
        let mut g = grid(20, columns - 1, &theme);
        g.handle(Action::Right, &theme);
        assert_eq!(g.focused(), columns);
        // Down into the short last row ends on its last picture.
        let mut g = grid(20, 0, &theme);
        for _ in 0..10 {
            g.handle(Action::Down, &theme);
        }
        assert_eq!(g.focused() / columns, 19 / columns);
        assert!(g.focused() <= 19);
        for _ in 0..30 {
            g.handle(Action::Right, &theme);
        }
        assert_eq!(g.focused(), 19);
        assert_eq!(g.handle(Action::Confirm, &theme), GridEvent::Picked(19));
        assert_eq!(g.handle(Action::Back, &theme), GridEvent::Cancel);
    }

    #[test]
    fn scrolls_to_keep_the_focused_picture_in_view() {
        let theme = Theme::clean();
        let (columns, rows) = (columns(&theme), visible_rows(&theme));
        let n = columns * (rows + 3);
        let mut g = grid(n, n - 1, &theme);
        let row = (n - 1) / columns;
        assert!(row >= g.top_row && row < g.top_row + rows);
        for _ in 0..n {
            g.handle(Action::Up, &theme);
        }
        assert_eq!(g.top_row, 0);
    }
}
