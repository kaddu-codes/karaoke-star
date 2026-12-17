//! The results screen. SPEC section 8, "Results", and design `07`.
//!
//! | Time   | What happens                                              |
//! |--------|-----------------------------------------------------------|
//! | 0.6 s  | All scores rise at the same speed, stars fill with them    |
//! | 3.4 s  | The last one stops, short pause                           |
//! | 4.1 s  | The crown drops onto the winner's avatar and bounces      |
//! | 4.65 s | It lands with sparkles: title, margin and highlights      |
//! | 5.1 s  | Buttons work                                              |
//!
//! Confirm during the count skips to the crown. Down opens the note list,
//! Up closes it. Time here is frame time: there is no song playing.
//!
//! Names, pictures, personal bests and the song record come from the game,
//! which compares with the saved scores (`ResultsInfo`). Guests with
//! points are offered "Save to a profile": a name, and the game makes the
//! profile with this score.

use crate::gpu::draw::{DrawList, MarkerShape, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::input::glyphs::Symbols;
use crate::input::{Action, Press};
use crate::library::thumbs::Picture;
use crate::scoring::highlights::Highlight;
use crate::scoring::{self, Difficulty, POINTS_PER_STAR};
use crate::screens::covers::Covers;
use crate::screens::sing::{PlayerResult, Results};
use crate::screens::sparkles::Sparkles;
use crate::sound::{self, Cue};
use crate::store::records::NameProblem;
use crate::store::settings::SparkleLevel;
use crate::strings;
use crate::theme::{Results as ResultsTheme, Rgba, Theme};
use crate::ui::Rect;
use crate::ui::name_dialog::{DialogEvent, NameDialog};
use crate::ui::neon;
use crate::ui::records::{self, Spin};
use crate::ui::widgets::{self, ButtonKind};

/// The design's timeline, in seconds from the screen appearing.
const COUNT: f64 = 0.6;
const STOP: f64 = 3.4;
const CROWN: f64 = 4.1;
const LAND: f64 = 4.65;
const OPEN: f64 = 5.1;
/// After this nothing moves (but sparkles finishing).
const SETTLED: f64 = 6.0;
/// A star grows by this much as it fills, then shrinks back.
const STAR_POP: f64 = 0.35;
/// Cards that didn't win fade to this.
const LOSER_DIM: f32 = 0.78;
/// Buttons before they work.
const FOOTER_WAITING: f32 = 0.3;
/// The note list opens and closes in this long.
const LIST_S: f64 = 0.3;

/// What the screen wants after an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultsNext {
    Stay,
    NextSong,
    SingAgain,
    ChangePlayers,
}

/// A guest's score is to be saved to a new profile: the player (as in
/// `Results::players`) and the name. The game answers with
/// `ResultsScreen::saved` or `ResultsScreen::name_problem`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveGuest {
    pub player: usize,
    /// 0 for P1.
    pub slot: usize,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    SaveGuest,
    ChangePlayers,
    SingAgain,
    NoteList,
    NextSong,
}

/// Who each card belongs to, and what the saved scores say.
#[derive(Debug, Clone, Default)]
pub struct ResultsInfo {
    /// One per player, in the order of `Results::players`.
    pub players: Vec<PlayerInfo>,
    /// Someone set a new record for this song.
    pub song_record: bool,
    /// Offer "Change players" (not for the `sing` command).
    pub can_change_players: bool,
    /// The "Scoring" setting was off: names only, no points or crown.
    pub scoring_off: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PlayerInfo {
    pub name: String,
    /// `None`: the player's marker shape instead.
    pub picture: Option<Picture>,
    pub personal_best: bool,
    /// A guest with points: it can be saved to a profile.
    pub can_save: bool,
}

/// One player's card, laid out once.
struct Card {
    result: PlayerResult,
    won: bool,
    tag: TextBlock,
    level: TextBlock,
    name: TextBlock,
    picture: Option<Picture>,
    highlight: Option<TextBlock>,
    /// "New personal best" in gold, or "Guest, not saved".
    personal_best: Option<(TextBlock, bool)>,
    can_save: bool,
    /// Name, hits and points of each note list row.
    rows: [(TextBlock, TextBlock, TextBlock); 3],
    /// The score shown now and its text.
    shown: Option<(u32, TextBlock)>,
}

pub struct ResultsScreen {
    theme: Theme,
    cards: Vec<Card>,
    /// The highest score: every count runs at the pace that reaches it.
    top: u32,
    t: f64,
    buttons_shown: Vec<Button>,
    focus: usize,
    list_open: bool,
    /// 0 closed to 1 open.
    list_amount: f64,
    sparkles: Sparkles,
    crown_sparked: bool,
    scoring_off: bool,
    /// Stars filled so far, to sound each new one.
    stars_heard: u32,
    /// The applause has played.
    cheered: bool,
    /// Someone set a personal best or the song's record.
    record: bool,
    /// Stars that have burst into sparkles, by card.
    stars_sparked: Vec<usize>,
    waiting: TextBlock,
    title: TextBlock,
    title_small: TextBlock,
    sub: Option<TextBlock>,
    buttons: Vec<TextBlock>,
    hide_list: TextBlock,
    /// Naming a guest: which player.
    dialog: Option<(usize, NameDialog)>,
    from_keyboard: bool,
    /// Where the footer's buttons were drawn, for pointing.
    button_rects: Vec<Rect>,
    /// The last frame's size, for the dialog's keys.
    area: (f32, f32),
    /// A save asked for, until the game takes it.
    save: Option<SaveGuest>,
    /// The winners' records (themes with `[records]`), turning once the
    /// crown has landed.
    spin: Spin,
}

impl ResultsScreen {
    /// The slots of everyone who won the crown.
    pub fn winner_slots(&self) -> Vec<usize> {
        self.cards
            .iter()
            .filter(|c| c.won)
            .map(|c| c.result.slot)
            .collect()
    }

    pub fn new(
        theme: Theme,
        results: Results,
        info: ResultsInfo,
        text: &mut Text,
    ) -> ResultsScreen {
        let r = &theme.results;
        let scores: Vec<u32> = results.players.iter().map(|p| p.outcome.total).collect();
        let teams = results.teams.as_deref();
        let mut won = scoring::winners(&scores, teams);
        // SPEC section 7: alone, the crown comes only with a personal best.
        if let ([alone], [player]) = (won.as_mut_slice(), info.players.as_slice()) {
            *alone = player.personal_best;
        }
        if info.scoring_off {
            won.iter_mut().for_each(|w| *w = false);
        }
        let top = scores.iter().copied().max().unwrap_or(0);

        let mut infos = info.players.clone();
        infos.resize_with(results.players.len(), PlayerInfo::default);
        let names: Vec<String> = results
            .players
            .iter()
            .zip(&mut infos)
            .map(|(p, info)| {
                if info.name.is_empty() {
                    strings::player_name(p.slot)
                } else {
                    info.name.clone()
                }
            })
            .collect();
        let winners: Vec<String> = names
            .iter()
            .zip(&won)
            .filter(|(_, w)| **w)
            .map(|(n, _)| n.clone())
            .collect();
        let title = match (results.players.len(), winners.len()) {
            _ if info.scoring_off => strings::tr(strings::THANKS_FOR_SINGING).to_owned(),
            (0 | 1, _) if top == 0 => strings::tr(strings::NOTHING_HEARD).to_owned(),
            (0 | 1, _) => strings::tr(strings::WELL_SUNG).to_owned(),
            // Nobody scored.
            (_, 0) => strings::tr(strings::NO_WINNER).to_owned(),
            (n, w) if w == n && teams.is_none() => strings::tr(strings::A_DRAW).to_owned(),
            _ => strings::wins(&winners),
        };
        let margin = scoring::margin(&scores, teams);
        let won_by = (results.players.len() > 1 && margin > 0)
            .then(|| strings::won_by(&strings::points(margin), teams.is_some()));
        let sub = match (won_by, info.song_record) {
            _ if info.scoring_off => Some(strings::tr(strings::SCORING_IS_OFF).to_owned()),
            (Some(by), true) => Some(strings::with_record(&by)),
            (Some(by), false) => Some(by),
            (None, true) => Some(strings::tr(strings::NEW_SONG_RECORD).to_owned()),
            (None, false) => None,
        };

        let style = TextStyle::new;
        let cards = results
            .players
            .into_iter()
            .zip(won)
            .zip(names.iter().zip(infos))
            .map(|((result, won), (name, info))| layout_card(text, r, result, won, name, info))
            .collect();
        let can_save = !info.scoring_off && infos_can_save(&info);
        let shown: Vec<Button> = [
            Button::SaveGuest,
            Button::ChangePlayers,
            Button::SingAgain,
            Button::NoteList,
            Button::NextSong,
        ]
        .into_iter()
        .filter(|b| *b != Button::ChangePlayers || info.can_change_players)
        .filter(|b| *b != Button::SaveGuest || can_save)
        .filter(|b| *b != Button::NoteList || !info.scoring_off)
        .collect();
        let buttons = shown
            .iter()
            .map(|b| match b {
                Button::SaveGuest => button(text, r, strings::tr(strings::SAVE_TO_PROFILE), false),
                Button::ChangePlayers => {
                    button(text, r, strings::tr(strings::CHANGE_PLAYERS), false)
                }
                Button::SingAgain => button(text, r, strings::tr(strings::SING_AGAIN), false),
                Button::NoteList => button(text, r, strings::tr(strings::SHOW_NOTE_LIST), false),
                Button::NextSong => button(text, r, strings::tr(strings::NEXT_SONG), true),
            })
            .collect();
        ResultsScreen {
            waiting: text.layout(
                strings::tr(strings::WINNER_IS),
                style(r.title_size, r.title_weight),
            ),
            title: text.layout(&title, style(r.title_size, r.title_weight)),
            title_small: text.layout(&title, style(r.title_small, r.title_weight)),
            sub: sub.map(|s| text.layout(&s, style(r.sub_size, r.sub_weight))),
            buttons,
            hide_list: button(text, r, strings::tr(strings::HIDE_NOTE_LIST), false),
            cards,
            top,
            // Without scores there is nothing to count: straight to the end.
            t: if info.scoring_off { SETTLED } else { 0.0 },
            scoring_off: info.scoring_off,
            focus: shown.len() - 1,
            buttons_shown: shown,
            list_open: false,
            list_amount: 0.0,
            sparkles: Sparkles::default(),
            crown_sparked: false,
            spin: Spin::default(),
            stars_heard: 0,
            stars_sparked: Vec::new(),
            cheered: false,
            record: !info.scoring_off
                && (info.song_record || info.players.iter().any(|p| p.personal_best)),
            theme,
            dialog: None,
            button_rects: Vec::new(),
            from_keyboard: false,
            area: (1280.0, 720.0),
            save: None,
        }
    }

    /// The save the player asked for, once.
    pub fn take_save(&mut self) -> Option<SaveGuest> {
        self.save.take()
    }

    /// The name won't do: the dialog says why.
    pub fn name_problem(&mut self, problem: NameProblem) {
        if let Some((_, dialog)) = &mut self.dialog {
            dialog.set_problem(problem);
        }
    }

    /// Saved: the card shows the new name and picture.
    pub fn saved(&mut self, player: usize, name: &str, picture: Picture, text: &mut Text) {
        self.dialog = None;
        let r = &self.theme.results;
        if let Some(card) = self.cards.get_mut(player) {
            card.name = text.layout(name, TextStyle::new(r.name_size, r.name_weight));
            card.picture = Some(picture);
            card.personal_best = None;
            card.can_save = false;
        }
        if !self.cards.iter().any(|c| c.can_save)
            && let Some(i) = self
                .buttons_shown
                .iter()
                .position(|b| *b == Button::SaveGuest)
        {
            self.buttons_shown.remove(i);
            self.buttons.remove(i);
            self.focus = self.focus.min(self.buttons_shown.len() - 1);
        }
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn is_animating(&self) -> bool {
        self.t < SETTLED
            || self.spin.is_turning()
            || !self.sparkles.is_empty()
            || (self.list_amount - f64::from(u8::from(self.list_open))).abs() > 0.0
    }

    /// `typed`: text from a real keyboard, for the name dialog.
    pub fn update(
        &mut self,
        presses: &[Press],
        (typed, from_keyboard): (&str, bool),
        dt: f64,
    ) -> ResultsNext {
        // A long frame (the window was moved) shouldn't skip the show.
        self.t += dt.min(0.1);
        self.from_keyboard = from_keyboard;
        self.cue_sounds();
        if let Some((_, dialog)) = &mut self.dialog {
            dialog.typed(typed);
        }
        for press in presses {
            if self.dialog.is_some() {
                self.on_dialog(press.action);
                continue;
            }
            // Held buttons don't repeat here.
            if press.repeat {
                continue;
            }
            let next = self.handle(press.action);
            if next != ResultsNext::Stay {
                return next;
            }
        }
        let target = f64::from(u8::from(self.list_open));
        let step = dt / LIST_S;
        self.list_amount += (target - self.list_amount).clamp(-step, step);
        self.sparkles.update(dt);
        if let Some(look) = &self.theme.records {
            let someone_won = self.cards.iter().any(|c| c.won);
            let wanted =
                someone_won && self.t >= LAND && self.sparkles.level() != SparkleLevel::Off;
            self.spin.update(dt as f32, wanted, look);
        }
        ResultsNext::Stay
    }

    /// A sound for each star as it fills, and applause when the crown
    /// lands (with a fanfare for a personal best or record).
    fn cue_sounds(&mut self) {
        if !self.scoring_off {
            let totals: Vec<u32> = self.cards.iter().map(|c| c.result.outcome.total).collect();
            let stars = stars_filled(&totals, pace(self.top, self.t));
            if stars > self.stars_heard {
                self.stars_heard = stars;
                sound::cue(Cue::Star);
            }
        }
        if !self.cheered && self.t >= LAND {
            self.cheered = true;
            sound::cue(Cue::Applause);
            if self.record {
                sound::cue(Cue::Best);
            }
        }
    }

    /// A pointer at `at` (SPEC section 11, Pointing): the button under it
    /// takes focus. Returns what a click there presses: during the count,
    /// a click anywhere skips it, like A.
    pub fn point(&mut self, at: (f32, f32)) -> Vec<Action> {
        let area = self.area;
        if let Some((_, dialog)) = &mut self.dialog {
            return dialog.point(at, &self.theme, area);
        }
        if self.t < OPEN {
            return vec![Action::Confirm];
        }
        match self.button_rects.iter().position(|r| r.contains(at)) {
            Some(i) if i < self.buttons_shown.len() => {
                self.focus = i;
                vec![Action::Confirm]
            }
            _ => Vec::new(),
        }
    }

    fn on_dialog(&mut self, action: Action) {
        let area = self.area;
        let Some((player, dialog)) = &mut self.dialog else {
            return;
        };
        match dialog.handle(action, self.from_keyboard, &self.theme, area) {
            DialogEvent::Stay => {}
            DialogEvent::Cancel => self.dialog = None,
            DialogEvent::Done(name) => {
                let slot = self.cards.get(*player).map_or(0, |c| c.result.slot);
                self.save = Some(SaveGuest {
                    player: *player,
                    slot,
                    name,
                })
            }
        }
    }

    fn handle(&mut self, action: Action) -> ResultsNext {
        if self.t < OPEN {
            // Confirm during the count skips to the crown.
            if action == Action::Confirm && self.t < CROWN {
                self.t = CROWN;
            }
            return ResultsNext::Stay;
        }
        match action {
            Action::Left => self.focus = self.focus.saturating_sub(1),
            Action::Right => self.focus = (self.focus + 1).min(self.buttons_shown.len() - 1),
            Action::Down => self.list_open = true,
            Action::Up => self.list_open = false,
            // The hint bar's shortcuts: X sings again.
            Action::Search => return ResultsNext::SingAgain,
            // Y changes players, when it is offered.
            Action::Random if self.buttons_shown.contains(&Button::ChangePlayers) => {
                return ResultsNext::ChangePlayers;
            }
            Action::Back => return ResultsNext::NextSong,
            Action::Confirm => match self.buttons_shown[self.focus] {
                Button::SaveGuest => {
                    if let Some(player) = self.cards.iter().position(|c| c.can_save) {
                        let title = strings::save_guest(self.cards[player].result.slot);
                        let dialog =
                            NameDialog::new(&title, strings::tr(strings::SAVE_GUEST_HELP), "");
                        self.dialog = Some((player, dialog));
                    }
                }
                Button::ChangePlayers => return ResultsNext::ChangePlayers,
                Button::SingAgain => return ResultsNext::SingAgain,
                Button::NoteList => self.list_open = !self.list_open,
                Button::NextSong => return ResultsNext::NextSong,
            },
            _ => {}
        }
        ResultsNext::Stay
    }

    /// `covers`: for the players' pictures.
    pub fn draw(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        symbols: Symbols,
        covers: &mut Covers,
    ) {
        let theme = &self.theme;
        let r = &theme.results;
        let ui = &theme.ui;
        let top = list.top_offset();
        let t = self.t;
        let open = self.list_amount as f32;
        neon::ground(list, &self.theme);
        let left = (list.width - 1280.0) / 2.0;
        neon::draw_scene(list, &r.scene, (left, top));
        // Something behind the cards would shine through a faded one: a
        // theme with a scene darkens them instead.
        let darken = !r.scene.is_empty();

        // The title, and the margin under it while the list is closed.
        let landed = t >= LAND;
        let title = match (landed, open > 0.5) {
            (false, _) => &self.waiting,
            (true, false) => &self.title,
            (true, true) => &self.title_small,
        };
        let title_y = r.title_y + top - (r.title_y / 2.0) * open;
        text.draw(
            list,
            title,
            (list.width - title.width) / 2.0,
            title_y,
            |_| ui.text,
        );
        if landed && let Some(sub) = &self.sub {
            let color = ui.text_soft.faded(1.0 - open);
            let y = title_y + title.height;
            text.draw(list, sub, (list.width - sub.width) / 2.0, y, |_| color);
        }

        // The cards, side by side.
        let n = self.cards.len().max(1) as f32;
        let room = list.width - 2.0 * r.card_margin - r.card_gap * (n - 1.0);
        let width = (room / n).min(r.card_width);
        let total = width * n + r.card_gap * (n - 1.0);
        let cards_top = r.cards_top + (r.cards_top_small - r.cards_top) * open + top;
        let run = progress(t, COUNT, STOP);
        let pace = pace(self.top, t);
        let crown_p = progress(t, CROWN, LAND);
        let someone_won = self.cards.iter().any(|c| c.won);
        let mut filled_stars = Vec::new();
        for (i, card) in self.cards.iter_mut().enumerate() {
            let x = (list.width - total) / 2.0 + i as f32 * (width + r.card_gap);
            let dim = if card.won || !someone_won {
                1.0
            } else {
                1.0 - (1.0 - LOSER_DIM) * crown_p as f32
            };
            let (alpha, shade) = if darken { (1.0, dim) } else { (dim, 1.0) };
            let card_mark = list.mark();
            let shown = (f64::from(card.result.outcome.total)).min(pace).round() as u32;
            if !self.scoring_off && card.shown.as_ref().is_none_or(|(s, _)| *s != shown) {
                let style = TextStyle::new(r.score_size, r.score_weight);
                card.shown = Some((shown, text.layout(&strings::points(shown), style)));
            }
            let picture = card.picture.as_ref().and_then(|p| {
                let mut uploads = Vec::new();
                let slot = covers.slot(p, &mut uploads);
                list.cover_uploads.extend(uploads);
                slot
            });
            let turn = if card.won { self.spin.angle } else { 0.0 };
            let stars = draw_card(
                list,
                text,
                theme,
                (card, picture, turn),
                (x, cards_top, width),
                alpha,
                open,
                (t, run),
            );
            if shade < 1.0 {
                list.darken_since(card_mark, shade);
            }
            filled_stars.push(stars);
        }
        // Each star bursts into sparkles as it fills.
        self.stars_sparked.resize(self.cards.len(), 0);
        for (card, (centres, filled)) in filled_stars.into_iter().enumerate() {
            let Some(heard) = self.stars_sparked.get_mut(card) else {
                continue;
            };
            for &(cx, cy) in centres.iter().take(filled).skip(*heard) {
                self.sparkles.burst(cx, cy, 0.0, &theme.sparkles);
            }
            *heard = (*heard).max(filled);
        }

        // The crown falls onto the winner (each winner, if they share).
        for (i, card) in self.cards.iter().enumerate() {
            if !card.won || t < CROWN {
                continue;
            }
            let x = (list.width - total) / 2.0 + i as f32 * (width + r.card_gap);
            let avatar_x = x + (width - r.avatar_size) / 2.0;
            let avatar_y = cards_top + r.head_height + r.avatar_top;
            let fall = r.crown_drop * (1.0 - bounce(crown_p)) as f32;
            list.crown(
                (avatar_x + r.crown_x, avatar_y + r.crown_y - fall),
                r.crown_width,
                r.crown_turn.to_radians(),
                (r.crown, r.crown_band),
                (r.crown_glow, r.crown_glow_color),
            );
        }
        if landed && !self.crown_sparked {
            self.crown_sparked = true;
            for (i, card) in self.cards.iter().enumerate() {
                if card.won {
                    let x = (list.width - total) / 2.0 + i as f32 * (width + r.card_gap);
                    let avatar_y = cards_top + r.head_height + r.avatar_top;
                    self.sparkles.crown(
                        x + width / 2.0,
                        avatar_y + r.crown_spark_y,
                        &theme.sparkles,
                    );
                }
            }
        }
        for spark in self.sparkles.iter() {
            let o = spark.opacity();
            let color = theme.sparkles.colors[spark.color % theme.sparkles.colors.len().max(1)];
            let shape = Shape::rounded(color.faded(o), spark.size / 2.0)
                .with_glow(theme.sparkles.glow_radius, theme.sparkles.glow.faded(o));
            list.rect(
                spark.x - spark.size / 2.0,
                spark.y - spark.size / 2.0,
                spark.size,
                spark.size,
                &shape,
            );
        }

        self.draw_footer(list, text);
        self.area = (list.width, list.height);
        let area = self.area;
        if let Some((_, dialog)) = &mut self.dialog {
            dialog.draw(list, text, &self.theme, symbols, area);
        }
    }

    fn draw_footer(&mut self, list: &mut DrawList, text: &mut Text) {
        self.button_rects = self.footer_rects(list);
        let theme = &self.theme;
        let r = &theme.results;
        let ui = &theme.ui;
        let y = list.height - r.footer_height;
        list.rect(0.0, y, list.width, list.height - y, &Shape::filled(ui.bar));
        let ready = self.t >= OPEN;
        let alpha = if ready { 1.0 } else { FOOTER_WAITING };
        for (i, rect) in self.button_rects.iter().enumerate() {
            let kind = if self.buttons_shown[i] == Button::NextSong {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            let focused = ready && i == self.focus;
            let label = self.label(i);
            widgets::button(list, text, theme, *rect, label, kind, focused, alpha);
        }
    }

    fn label(&self, i: usize) -> &TextBlock {
        if self.buttons_shown[i] == Button::NoteList && self.list_open {
            &self.hide_list
        } else {
            &self.buttons[i]
        }
    }

    /// The footer's buttons, centred in a row.
    fn footer_rects(&self, list: &DrawList) -> Vec<Rect> {
        let r = &self.theme.results;
        let buttons = &self.buttons_shown;
        let widths: Vec<f32> = (0..buttons.len())
            .map(|i| {
                let padding = if buttons[i] == Button::NextSong {
                    r.primary_padding
                } else {
                    r.button_padding
                };
                self.label(i).width + 2.0 * padding
            })
            .collect();
        let total: f32 =
            widths.iter().sum::<f32>() + r.button_gap * widths.len().saturating_sub(1) as f32;
        let mut x = (list.width - total) / 2.0;
        let y = list.height - r.footer_height;
        let button_y = y + (r.footer_height - r.button_height) / 2.0;
        widths
            .iter()
            .map(|&w| {
                let rect = Rect::new(x, button_y, w, r.button_height);
                x += w + r.button_gap;
                rect
            })
            .collect()
    }
}

/// One card: its top left and width, how faded it is, how far the note
/// list is open, and the time and the count's progress.
#[allow(clippy::too_many_arguments)]
fn draw_card(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    (card, picture, turn): (&Card, Option<usize>, f32),
    (x, y, width): (f32, f32, f32),
    alpha: f32,
    open: f32,
    (t, run): (f64, f64),
) -> (Vec<(f32, f32)>, usize) {
    let mut stars = (Vec::new(), 0);
    let r = &theme.results;
    let ui = &theme.ui;
    // Losers fade towards the background, staying solid so overlapping
    // shapes don't show through each other.
    let dim = |c: Rgba| c.mixed(ui.ground, 1.0 - alpha);
    let slot = card.result.slot.min(3);
    let color = theme.players.colors[slot];
    let landed = t >= LAND;

    // Heights from the top of the card down.
    let avatar_y = y + r.head_height + r.avatar_top;
    let name_y = avatar_y + r.avatar_size + r.name_top;
    let score_y = name_y + card.name.height;
    let score_h = card.shown.as_ref().map_or(r.score_size, |(_, b)| b.height);
    let stars_y = score_y + score_h + r.stars_top;
    let high_y = stars_y + r.star_size + r.highlight_top;
    let high_h = card.highlight.as_ref().map_or(0.0, |h| h.height);
    let best_y = high_y + high_h;
    let best_h = card.personal_best.as_ref().map_or(0.0, |(h, _)| h.height);
    let body_bottom = best_y + best_h + r.card_bottom;
    let list_h = (3.0 * r.row_height + 2.0 * r.list_top) * open;

    // The card and its coloured head, square at the bottom.
    let card_h = body_bottom + list_h - y;
    list.rect(
        x,
        y,
        width,
        card_h,
        &Shape::rounded(dim(ui.card), ui.card_radius),
    );
    list.rect(
        x,
        y,
        width,
        r.head_height,
        &Shape::rounded(dim(color), ui.card_radius),
    );
    list.rect(
        x,
        y + r.head_height - ui.card_radius,
        width,
        ui.card_radius,
        &Shape::filled(dim(color)),
    );
    let ink = dim(ui.accent_text);
    let pad = r.head_padding;
    let icon_y = y + r.head_height / 2.0;
    list.marker(
        (x + pad + r.head_icon / 2.0, icon_y),
        r.head_icon,
        MarkerShape::for_slot(slot),
        ink,
        0.0,
        Rgba::TRANSPARENT,
    );
    let tag_x = x + pad + r.head_icon + r.head_gap;
    text.draw(
        list,
        &card.tag,
        tag_x,
        icon_y - card.tag.height / 2.0,
        |_| ink,
    );
    text.draw(
        list,
        &card.level,
        x + width - pad - card.level.width,
        icon_y - card.level.height / 2.0,
        |_| ink,
    );

    // The avatar: a ring, gold for the winner once the crown lands, and the
    // picture, or the player's marker shape without one. With records, one
    // behind it, its label in the player's colour.
    let centre = (x + width / 2.0, avatar_y + r.avatar_size / 2.0);
    if let Some(look) = &theme.records {
        let at = (centre, look.results_size, look.label);
        records::draw(list, look, at, records::colored(dim(color)), turn, 1.0);
    }
    let ring = if card.won && landed {
        theme.notes.gold
    } else {
        color
    };
    let outer = r.avatar_size + 2.0 * r.avatar_ring;
    let ring_radius = r.avatar_radius * outer / r.avatar_size;
    list.rect(
        centre.0 - outer / 2.0,
        centre.1 - outer / 2.0,
        outer,
        outer,
        &Shape::rounded(dim(ring), ring_radius),
    );
    list.rect(
        centre.0 - r.avatar_size / 2.0,
        centre.1 - r.avatar_size / 2.0,
        r.avatar_size,
        r.avatar_size,
        &Shape::rounded(dim(ui.drawer), r.avatar_radius),
    );
    match picture {
        Some(picture) => {
            let rect = (
                centre.0 - r.avatar_size / 2.0,
                centre.1 - r.avatar_size / 2.0,
                r.avatar_size,
                r.avatar_size,
            );
            list.cover(rect, picture, r.avatar_radius, 1.0);
            if alpha < 1.0 {
                let fade = ui.ground.faded(1.0 - alpha);
                list.rect(
                    rect.0,
                    rect.1,
                    rect.2,
                    rect.3,
                    &Shape::rounded(fade, r.avatar_radius),
                );
            }
        }
        None => list.marker(
            centre,
            r.avatar_mark,
            MarkerShape::for_slot(slot),
            dim(color),
            0.0,
            Rgba::TRANSPARENT,
        ),
    }

    let centred = |list: &mut DrawList, text: &mut Text, block: &TextBlock, y: f32, color: Rgba| {
        text.draw(list, block, x + (width - block.width) / 2.0, y, |_| color);
    };
    centred(list, text, &card.name, name_y, dim(ui.text));
    if let Some((shown, block)) = &card.shown {
        centred(list, text, block, score_y, dim(ui.text));

        // Five stars that fill with the score, in the difficulty's metal.
        let metal = match card.result.difficulty {
            Difficulty::Easy => theme.stars.easy,
            Difficulty::Medium => theme.stars.medium,
            Difficulty::Hard => theme.stars.hard,
        };
        let row = 5.0 * r.star_size + 4.0 * r.star_gap;
        for k in 0..5 {
            let over = f64::from(*shown) / POINTS_PER_STAR - f64::from(k);
            let fill = over.clamp(0.0, 1.0) as f32;
            let pop = star_pop(over, run) as f32;
            let size = r.star_size * pop;
            let cx =
                x + (width - row) / 2.0 + r.star_size / 2.0 + k as f32 * (r.star_size + r.star_gap);
            let cy = stars_y + r.star_size / 2.0;
            // A full star flashes as it pops.
            let flash = ((pop - 1.0) / STAR_POP as f32).clamp(0.0, 1.0);
            list.star(
                (cx, cy),
                size,
                fill,
                dim(metal),
                dim(theme.stars.empty),
                (r.star_flash * flash, metal.faded(flash)),
            );
            stars.0.push((cx, cy));
            if over >= 1.0 {
                stars.1 += 1;
            }
        }
    }
    if landed && let Some(high) = &card.highlight {
        centred(list, text, high, high_y, dim(ui.text));
    }
    if landed && let Some((best, gold)) = &card.personal_best {
        let ink = if *gold {
            theme.notes.gold
        } else {
            ui.text_soft
        };
        centred(list, text, best, best_y, dim(ink));
    }

    // The note list, folding down from the card.
    if open > 0.0 {
        let list_y = body_bottom;
        // Rounded at the bottom like the card, square where it meets it.
        let drawer = dim(ui.drawer).faded(open);
        let corner = ui.card_radius.min(list_h / 2.0);
        list.rect(x, list_y, width, list_h, &Shape::rounded(drawer, corner));
        list.rect(x, list_y, width, corner, &Shape::filled(drawer));
        let pad = r.list_padding;
        for (k, (name, hit, points)) in card.rows.iter().enumerate() {
            let row_y = list_y + r.list_top + k as f32 * r.row_height;
            if row_y + r.row_height > list_y + list_h + 1.0 {
                break;
            }
            let ink = if k == 1 { theme.notes.gold } else { ui.text }.faded(alpha * open);
            let soft = ui.text_soft.faded(alpha * open);
            let mid = row_y + r.row_height / 2.0;
            text.draw(list, name, x + pad, mid - name.height / 2.0, |_| ink);
            let points_x = x + width - pad - points.width;
            text.draw(list, points, points_x, mid - points.height / 2.0, |_| ink);
            let hit_x = points_x - r.row_gap - hit.width;
            text.draw(list, hit, hit_x, mid - hit.height / 2.0, |_| soft);
        }
    }
    stars
}

fn infos_can_save(info: &ResultsInfo) -> bool {
    info.players.iter().any(|p| p.can_save)
}

/// A player's card with its text laid out.
fn layout_card(
    text: &mut Text,
    r: &ResultsTheme,
    result: PlayerResult,
    won: bool,
    name: &str,
    info: PlayerInfo,
) -> Card {
    let style = TextStyle::new;
    let o = result.outcome;
    let mut row = |label: &str, hit: u32, total: u32, points: f64| {
        (
            text.layout(label, style(r.row_size, r.row_weight)),
            text.layout(
                &strings::of(hit, total),
                style(r.row_hit_size, r.row_weight),
            ),
            text.layout(
                &strings::points(points.round() as u32),
                style(r.row_size, r.head_weight),
            ),
        )
    };
    let rows = [
        row(
            strings::tr(strings::NOTES),
            o.notes_hit,
            o.notes_total,
            o.note_points,
        ),
        row(
            strings::tr(strings::GOLDEN_NOTES),
            o.golden_hit,
            o.golden_total,
            o.golden_points,
        ),
        row(
            strings::tr(strings::PERFECT_LINES),
            o.lines_perfect,
            o.lines_total,
            o.line_points,
        ),
    ];
    Card {
        tag: text.layout(
            &strings::player(result.slot),
            style(r.head_size, r.head_weight),
        ),
        level: text.layout(
            difficulty_name(result.difficulty),
            style(r.level_size, r.level_weight),
        ),
        name: text.layout(name, style(r.name_size, r.name_weight)),
        picture: info.picture,
        personal_best: match (info.personal_best, info.can_save) {
            (true, _) => Some(strings::tr(strings::PERSONAL_BEST)),
            (false, true) => Some(strings::tr(strings::GUEST_NOT_SAVED)),
            (false, false) => None,
        }
        .map(|note| {
            (
                text.layout(note, style(r.highlight_size * 0.88, r.highlight_weight)),
                info.personal_best,
            )
        }),
        can_save: info.can_save,
        highlight: result.highlight.map(|h| {
            text.layout(
                &highlight_text(h),
                style(r.highlight_size, r.highlight_weight),
            )
        }),
        rows,
        shown: None,
        result,
        won,
    }
}

/// A button's label: "Next song" is the big one.
fn button(text: &mut Text, r: &ResultsTheme, label: &str, primary: bool) -> TextBlock {
    if primary {
        text.layout(label, TextStyle::new(r.primary_size, r.primary_weight))
    } else {
        text.layout(label, TextStyle::new(r.button_size, r.button_weight))
    }
}

fn difficulty_name(difficulty: Difficulty) -> &'static str {
    match difficulty {
        Difficulty::Easy => strings::tr(strings::DIFFICULTY_EASY),
        Difficulty::Medium => strings::tr(strings::DIFFICULTY_MEDIUM),
        Difficulty::Hard => strings::tr(strings::DIFFICULTY_HARD),
    }
}

fn highlight_text(highlight: Highlight) -> String {
    match highlight {
        Highlight::AllGolden => strings::tr(strings::ALL_GOLDEN).to_owned(),
        Highlight::Streak(n) => strings::streak(n),
        Highlight::BestLine(f) => strings::best_line((f * 100.0).round() as u32),
        Highlight::LongNote(s) => strings::long_note(s),
        Highlight::StrongFinish => strings::tr(strings::STRONG_FINISH).to_owned(),
        Highlight::MostImproved(up) => strings::improved(&strings::points(up)),
    }
}

/// How far `t` is from `from` to `to`, 0 to 1.
/// The points every count has reached at `t`: all rise at one pace,
/// slowing towards the top score.
fn pace(top: u32, t: f64) -> f64 {
    let run = progress(t, COUNT, STOP);
    f64::from(top) * (1.0 - (1.0 - run) * (1.0 - run))
}

/// Full stars on all cards together, with the counts at `pace`.
fn stars_filled(totals: &[u32], pace: f64) -> u32 {
    totals
        .iter()
        .map(|&total| ((f64::from(total).min(pace) / POINTS_PER_STAR).floor() as u32).min(5))
        .sum()
}

fn progress(t: f64, from: f64, to: f64) -> f64 {
    ((t - from) / (to - from)).clamp(0.0, 1.0)
}

/// The crown's fall: down, a bounce, a smaller one, rest. 0 to 1 in, 0 (up)
/// to 1 (landed) out. The design's curve.
fn bounce(p: f64) -> f64 {
    if p < 0.55 {
        (p / 0.55).powi(2)
    } else if p < 0.82 {
        1.0 - 0.16 * (1.0 - ((p - 0.685) / 0.135).powi(2))
    } else {
        1.0 - 0.04 * (1.0 - ((p - 0.91) / 0.09).powi(2))
    }
}

/// A star's size while the count runs: it grows as it fills up, and
/// settles back once the count stops.
fn star_pop(over: f64, run: f64) -> f64 {
    if run < 1.0 && (1.0..1.3).contains(&over) {
        1.0 + STAR_POP * (1.3 - over) / 0.3
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crown_falls_bounces_and_lands() {
        assert_eq!(bounce(0.0), 0.0);
        assert!((bounce(0.55) - 1.0).abs() < 1e-9);
        // Up again a little, then down.
        assert!(bounce(0.685) < 0.9);
        assert!((bounce(0.82) - 1.0).abs() < 1e-9);
        assert!((bounce(1.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn stars_pop_as_they_fill_during_the_count() {
        assert_eq!(star_pop(0.5, 0.5), 1.0);
        assert!(star_pop(1.0, 0.5) > 1.3);
        assert_eq!(star_pop(1.0, 1.0), 1.0);
        assert_eq!(star_pop(1.5, 0.5), 1.0);
    }

    #[test]
    fn a_guest_is_saved_to_a_profile() {
        let mut text = Text::built_in_only();
        let player = |slot, total| PlayerResult {
            slot,
            voice: 0,
            difficulty: Difficulty::Medium,
            outcome: scoring::Outcome {
                total,
                ..scoring::Outcome::default()
            },
            earned: Vec::new(),
            highlight: None,
        };
        let results = Results {
            players: vec![player(0, 5000), player(1, 6000)],
            teams: None,
        };
        let info = ResultsInfo {
            players: vec![
                PlayerInfo {
                    name: "Mika".to_owned(),
                    ..PlayerInfo::default()
                },
                PlayerInfo {
                    name: "Guest".to_owned(),
                    can_save: true,
                    ..PlayerInfo::default()
                },
            ],
            ..ResultsInfo::default()
        };
        let mut s = ResultsScreen::new(Theme::clean(), results, info, &mut text);
        assert_eq!(s.buttons_shown[0], Button::SaveGuest);
        let press = |action| Press {
            action,
            repeat: false,
        };
        s.t = SETTLED;
        s.focus = 0;
        s.update(&[press(Action::Confirm)], ("", false), 0.0);
        assert!(s.has_dialog());
        s.update(&[press(Action::Confirm)], ("Lena", true), 0.0);
        let save = s.take_save();
        assert_eq!(
            save,
            Some(SaveGuest {
                player: 1,
                slot: 1,
                name: "Lena".to_owned()
            })
        );
        s.saved(1, "Lena", Picture::Avatar(2), &mut text);
        assert!(!s.has_dialog());
        assert!(!s.buttons_shown.contains(&Button::SaveGuest));
        // Focus moves to the button that took its place.
        assert_eq!(s.buttons_shown[s.focus], Button::SingAgain);
    }

    #[test]
    fn stars_sound_as_they_fill() {
        let per = POINTS_PER_STAR as u32;
        // Two cards: 2.5 and 4 stars' worth.
        let totals = [per * 5 / 2, per * 4];
        let top = per * 4;
        let mut heard = Vec::new();
        let mut last = 0;
        let mut t = 0.0;
        while t < SETTLED {
            let now = stars_filled(&totals, pace(top, t));
            if now > last {
                heard.push(now);
                last = now;
            }
            t += 1.0 / 60.0;
        }
        assert_eq!(heard.last(), Some(&6));
        assert!(heard.len() >= 3, "{heard:?}");
    }

    #[test]
    fn progress_is_clamped() {
        assert_eq!(progress(0.0, COUNT, STOP), 0.0);
        assert_eq!(progress(2.0, COUNT, STOP), 0.5);
        assert_eq!(progress(9.0, COUNT, STOP), 1.0);
    }
}
