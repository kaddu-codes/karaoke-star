//! Setting up the Wii Remote pointer (SPEC section 11, Pointing): point at
//! a target near the top left and one near the bottom right, pressing A
//! at each. Their aims give how the remote's aim maps to the window, so the
//! pointer reaches every edge at any distance. Beside it, what the camera
//! sees: both of the bar's lights, one, or none, which shows why a pointer
//! falters near an edge.

use crate::gpu::draw::{DrawList, Shape};
use crate::gpu::text::{Text, TextStyle};
use crate::input::aim::Calibration;
use crate::input::glyphs::{Glyph, Symbols};
use crate::input::wiimote::RemoteView;
use crate::input::{Action, Press};
use crate::sound::{self, Cue};
use crate::strings;
use crate::theme::{Rgba, Theme};
use crate::ui::hints::HintBar;
use crate::ui::neon;
use crate::ui::text_cache::TextCache;

/// The targets, as fractions of the window: near two corners, so the
/// edges are reached without turning the bar out of the camera's view.
pub const TARGETS: [(f32, f32); 2] = [(0.12, 0.15), (0.88, 0.85)];

/// The camera's image, in its pixels.
const CAMERA: (f32, f32) = (1024.0, 768.0);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    /// Pointing at target `i`.
    Target(usize),
    /// Set up: the pointer can be tried.
    Done,
    /// The aims didn't make sense; A starts again.
    Failed,
}

/// What the screen wants after the presses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SetupNext {
    Stay,
    /// A new setup, in use from now on.
    Set(Calibration),
    /// Back to the settings.
    Leave,
}

pub struct WiiSetup {
    theme: Theme,
    step: Step,
    /// Each target's aim, as measured.
    aims: Vec<(f32, f32)>,
    views: Vec<RemoteView>,
    cache: TextCache,
    hints: HintBar,
}

impl WiiSetup {
    pub fn new(theme: Theme) -> WiiSetup {
        let mut screen = WiiSetup {
            theme,
            step: Step::Target(0),
            aims: Vec::new(),
            views: Vec::new(),
            cache: TextCache::default(),
            hints: HintBar::new(&[]),
        };
        screen.set_hints();
        screen
    }

    /// What the remotes see now. Call each frame.
    pub fn set_views(&mut self, views: Vec<RemoteView>) {
        self.views = views;
    }

    /// The remote being set up: the first that sees the bar.
    fn remote(&self) -> Option<&RemoteView> {
        self.views
            .iter()
            .find(|v| !v.dots.is_empty())
            .or(self.views.first())
    }

    /// A click anywhere, or A on a pointing remote, is A.
    pub fn point(&mut self, _at: (f32, f32)) -> Vec<Action> {
        vec![Action::Confirm]
    }

    pub fn update(&mut self, presses: &[Press]) -> SetupNext {
        for press in presses {
            let next = self.handle(press.action);
            if next != SetupNext::Stay {
                self.set_hints();
                return next;
            }
        }
        self.set_hints();
        SetupNext::Stay
    }

    fn handle(&mut self, action: Action) -> SetupNext {
        match action {
            Action::Back | Action::Pause => return SetupNext::Leave,
            Action::Search => self.start_over(),
            Action::Confirm => match self.step {
                Step::Target(i) => {
                    let Some(aim) = self.remote().and_then(|r| r.aim) else {
                        sound::cue(Cue::Cant);
                        return SetupNext::Stay;
                    };
                    self.aims.push(aim);
                    if i + 1 < TARGETS.len() {
                        self.step = Step::Target(i + 1);
                    } else {
                        let found = Calibration::from_targets(
                            (self.aims[0], TARGETS[0]),
                            (self.aims[1], TARGETS[1]),
                        );
                        self.aims.clear();
                        match found {
                            Some(calibration) => {
                                self.step = Step::Done;
                                return SetupNext::Set(calibration);
                            }
                            None => {
                                self.step = Step::Failed;
                                sound::cue(Cue::Cant);
                            }
                        }
                    }
                }
                Step::Done | Step::Failed => self.start_over(),
            },
            _ => {}
        }
        SetupNext::Stay
    }

    fn start_over(&mut self) {
        self.step = Step::Target(0);
        self.aims.clear();
    }

    fn set_hints(&mut self) {
        let confirm = match self.step {
            Step::Target(_) => strings::HINT_SET_TARGET,
            Step::Done | Step::Failed => strings::HINT_START_OVER,
        };
        self.hints.set(&[
            (Glyph::Action(Action::Confirm), confirm),
            (Glyph::Action(Action::Search), strings::HINT_START_OVER),
            (Glyph::Action(Action::Back), strings::HINT_BACK),
        ]);
    }

    fn instruction(&self) -> &'static str {
        match self.step {
            Step::Target(0) => strings::SETUP_FIRST,
            Step::Target(_) => strings::SETUP_SECOND,
            Step::Done => strings::SETUP_DONE,
            Step::Failed => strings::SETUP_FAILED,
        }
    }

    fn status(&self) -> &'static str {
        match self.remote() {
            None => strings::SETUP_NO_REMOTE,
            Some(r) => match r.dots.len() {
                0 => strings::SETUP_SEES_NOTHING,
                1 => strings::SETUP_SEES_ONE,
                _ => strings::SETUP_SEES_BOTH,
            },
        }
    }

    /// Everything fills the window: the targets are at fractions of it.
    pub fn draw(&mut self, list: &mut DrawList, text: &mut Text, symbols: Symbols) {
        let theme = &self.theme;
        let ui = &theme.ui;
        let w = &theme.widgets;
        text.set_family(&theme.font);
        neon::ground(list, theme);
        let top = list.top_offset();
        let title = self.cache.get(
            text,
            strings::tr(strings::WII_POINTER),
            TextStyle::new(w.title_size, w.title_weight),
        );
        text.draw(list, title, w.content_padding, top + w.content_top, |_| {
            ui.text
        });

        // What the camera sees, in the middle: as the remote sees it, so
        // a light leaving the picture shows before the pointer falters.
        // What to do is above it, clear of the targets in the corners.
        let cw = w.setup_camera_width;
        let ch = cw * CAMERA.1 / CAMERA.0;
        let (bx, by) = ((list.width - cw) / 2.0, (list.height - ch) / 2.0);
        let said = self.cache.get(
            text,
            strings::tr(self.instruction()),
            TextStyle::new(w.row_title_size, w.row_title_weight),
        );
        let (sx, sy) = (
            (list.width - said.width) / 2.0,
            by - w.row_gap - said.height,
        );
        text.draw(list, said, sx, sy, |_| ui.text);
        list.rect(bx, by, cw, ch, &Shape::rounded(ui.well, ui.card_radius));
        if let Some(remote) = self.remote() {
            let color = theme.players.colors[remote.slot % 4];
            let d = w.setup_dot_size;
            for (dx, dy) in &remote.dots {
                // The camera's y is up.
                let px = bx + dx / CAMERA.0 * cw;
                let py = by + (1.0 - dy / CAMERA.1) * ch;
                let dot = Shape::rounded(color, d / 2.0);
                list.rect(px - d / 2.0, py - d / 2.0, d, d, &dot);
            }
        }
        let status = self.cache.get(
            text,
            strings::tr(self.status()),
            TextStyle::new(w.row_help_size, w.row_help_weight),
        );
        let sx = (list.width - status.width) / 2.0;
        text.draw(list, status, sx, by + ch + w.row_gap, |_| ui.text_soft);

        if let Step::Target(i) = self.step {
            let (fx, fy) = TARGETS[i];
            draw_target(list, theme, (fx * list.width, fy * list.height));
        }
        self.hints.draw(list, text, theme, symbols);
    }
}

/// A ring with a dot in its middle, centred on `(x, y)`.
fn draw_target(list: &mut DrawList, theme: &Theme, (x, y): (f32, f32)) {
    let w = &theme.widgets;
    let size = w.setup_target_size;
    let ring = Shape::rounded(Rgba::TRANSPARENT, size / 2.0).with_outline(w.focus_width, w.focus);
    list.rect(x - size / 2.0, y - size / 2.0, size, size, &ring);
    let d = w.setup_dot_size;
    let dot = Shape::rounded(w.focus, d / 2.0);
    list.rect(x - d / 2.0, y - d / 2.0, d, d, &dot);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(dots: usize, aim: Option<(f32, f32)>) -> Vec<RemoteView> {
        vec![RemoteView {
            slot: 0,
            dots: vec![(500.0, 400.0); dots],
            aim,
        }]
    }

    fn press(s: &mut WiiSetup, action: Action) -> SetupNext {
        s.update(&[Press::new(action)])
    }

    #[test]
    fn two_targets_set_it_up() {
        let mut s = WiiSetup::new(Theme::clean());
        s.set_views(view(2, Some((-1.2, 0.9))));
        assert_eq!(press(&mut s, Action::Confirm), SetupNext::Stay);
        s.set_views(view(2, Some((1.6, -0.5))));
        let SetupNext::Set(c) = press(&mut s, Action::Confirm) else {
            panic!("set up");
        };
        let (x, y) = c.apply((1.6, -0.5));
        assert!((x - TARGETS[1].0).abs() < 1e-4 && (y - TARGETS[1].1).abs() < 1e-4);
        assert_eq!(s.step, Step::Done);
        // A again starts over; B leaves.
        press(&mut s, Action::Confirm);
        assert_eq!(s.step, Step::Target(0));
        assert_eq!(press(&mut s, Action::Back), SetupNext::Leave);
    }

    #[test]
    fn nothing_is_set_without_the_bar_or_with_nonsense() {
        let mut s = WiiSetup::new(Theme::clean());
        s.set_views(view(0, None));
        press(&mut s, Action::Confirm);
        assert_eq!(s.step, Step::Target(0), "the bar wasn't seen");
        // The same aim for both targets.
        s.set_views(view(2, Some((0.0, 0.0))));
        press(&mut s, Action::Confirm);
        assert_eq!(press(&mut s, Action::Confirm), SetupNext::Stay);
        assert_eq!(s.step, Step::Failed);
    }
}
