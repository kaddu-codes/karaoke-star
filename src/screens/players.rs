//! "Who's singing?": one card per microphone, between the song list and
//! singing. SPEC section 8, "Players", design `04`.
//!
//! Each card shows the slot's colour and shape, the singer's picture and
//! name with arrows to change it, their best on this song, the duet part,
//! the difficulty and the mic's live level. A profile can be on one card
//! only; Guest on any number; "Sitting out" ignores the mic. The last
//! line-up is preselected.
//!
//! Y names a new singer (a profile) for the focused card, with an
//! on-screen keyboard. Editing and deleting profiles comes with the
//! settings screen (milestone 10b).

use crate::audio::mic::{Heard, Mic};
use crate::avatars;
use crate::gpu::draw::{DrawList, MarkerShape, Shape};
use crate::gpu::text::{Text, TextStyle};
use crate::input::glyphs::{Glyph, Symbols};
use crate::input::repeat::Direction;
use crate::input::{Action, Press};
use crate::library::LibrarySong;
use crate::library::thumbs::Picture;
use crate::scoring::Difficulty;
use crate::screens::covers::Covers;
use crate::screens::sing::SingerSetup;
use crate::screens::sing::singers::default_part;
use crate::store::records::{NameProblem, Records, Seat};
use crate::store::writer::{Write, Writer};
use crate::strings;
use crate::theme::{Rgba, Theme};
use crate::ui::hints::HintBar;
use crate::ui::text_cache::TextCache;
use crate::ui::widgets::{self, ButtonKind};
use crate::ui::{Rect, focus};

/// The longest name, in letters.
const MAX_NAME: usize = 20;

/// What the screen wants after an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayersNext {
    Stay,
    Start,
    Back,
}

/// A control on a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Previous,
    Next,
    Part,
    Level,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// A card, by slot.
    Card(usize, Spot),
    Back,
    Start,
}

/// A connected mic's card.
#[derive(Debug, Clone, PartialEq)]
struct Card {
    slot: usize,
    seat: Seat,
    /// The duet part chosen with "Sings"; `None` until then: the default.
    part: Option<usize>,
    /// A guest's difficulty on this card.
    guest_difficulty: Difficulty,
    level: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Letter(char),
    Space,
    Delete,
    Done,
}

/// The name dialog's keys: (key, row, column, columns wide).
fn name_keys() -> Vec<(Key, usize, usize, usize)> {
    let mut out = Vec::new();
    for (row, letters) in ["ABCDEFGHIJ", "KLMNOPQRST", "UVWXYZ-.", "1234567890"]
        .iter()
        .enumerate()
    {
        for (col, c) in letters.chars().enumerate() {
            out.push((Key::Letter(c), row, col, 1));
        }
    }
    out.push((Key::Space, 4, 0, 4));
    out.push((Key::Delete, 4, 4, 3));
    out.push((Key::Done, 4, 7, 3));
    out
}

struct Dialog {
    slot: usize,
    name: String,
    /// Index into `name_keys()`.
    key: usize,
    problem: Option<NameProblem>,
}

/// Who sings, for the singing screen, and what to remember.
pub struct Lineup {
    pub singers: Vec<SingerSetup>,
    /// Who sat where, by slot: for saving scores, and the next time.
    pub seats: [Option<Seat>; 4],
    /// Mics sitting out, kept open for the next song.
    pub benched: Vec<(usize, Mic)>,
}

pub struct PlayersScreen {
    theme: Theme,
    song: LibrarySong,
    cards: Vec<Card>,
    mics: Vec<(usize, Mic)>,
    focus: Focus,
    dialog: Option<Dialog>,
    hints: HintBar,
    dialog_hints: HintBar,
    /// The name dialog's hints when typing on a real keyboard.
    typing_hints: HintBar,
    /// The last input came from a real keyboard.
    from_keyboard: bool,
    cache: TextCache,
    heard: Vec<Heard>,
    /// The last frame's size in design units.
    size: (f32, f32),
}

impl PlayersScreen {
    /// `mics` with their slots: kept from the last song, or new.
    pub fn new(
        theme: Theme,
        song: LibrarySong,
        mics: Vec<(usize, Mic)>,
        records: &Records,
        guest: Difficulty,
    ) -> PlayersScreen {
        let slots: Vec<usize> = mics.iter().map(|(slot, _)| *slot).collect();
        let mut screen = PlayersScreen::without_mics(theme, song, &slots, records, guest);
        screen.mics = mics;
        screen
    }

    /// The cards for these slots, with no mics behind them: for tests, and
    /// the first step of `new`.
    fn without_mics(
        theme: Theme,
        song: LibrarySong,
        slots: &[usize],
        records: &Records,
        guest: Difficulty,
    ) -> PlayersScreen {
        let mut screen = PlayersScreen {
            theme,
            song,
            cards: Vec::new(),
            mics: Vec::new(),
            focus: Focus::Start,
            dialog: None,
            hints: HintBar::new(&[
                (Glyph::Action(Action::Confirm), strings::HINT_CHANGE),
                (Glyph::Action(Action::Back), strings::HINT_BACK_TO_SONGS),
                (Glyph::Tabs, strings::HINT_NEXT_PLAYER),
                (Glyph::Action(Action::Random), strings::HINT_NEW_SINGER),
                (Glyph::Action(Action::Pause), strings::HINT_START),
            ]),
            dialog_hints: HintBar::new(&[
                (Glyph::Action(Action::Confirm), strings::HINT_TYPE),
                (Glyph::Action(Action::Back), strings::HINT_DELETE),
                (Glyph::Action(Action::Search), strings::HINT_SPACE),
                (Glyph::Action(Action::Pause), strings::HINT_DONE),
            ]),
            typing_hints: HintBar::new(&[
                (Glyph::Action(Action::Confirm), strings::HINT_DONE),
                (Glyph::Action(Action::Back), strings::HINT_CANCEL),
            ]),
            from_keyboard: false,
            cache: TextCache::default(),
            heard: Vec::new(),
            size: (1280.0, 720.0),
        };
        for &slot in slots.iter().take(4) {
            screen.add_card(slot, records, guest);
        }
        if let Some(first) = screen.cards.first() {
            screen.focus = Focus::Card(first.slot, Spot::Next);
        }
        screen
    }

    fn add_card(&mut self, slot: usize, records: &Records, guest: Difficulty) {
        let taken = |seat: Seat| self.cards.iter().any(|c| c.seat == seat);
        let seat = match records.lineup.get(slot).copied().flatten() {
            Some(Seat::Profile(id))
                if records.profile(id).is_some() && !taken(Seat::Profile(id)) =>
            {
                Seat::Profile(id)
            }
            Some(Seat::Out) => Seat::Out,
            _ => Seat::Guest,
        };
        self.cards.push(Card {
            slot,
            seat,
            part: None,
            guest_difficulty: guest,
            level: 0.0,
        });
        self.cards.sort_by_key(|c| c.slot);
    }

    /// A mic was plugged in: it gets the lowest free slot. False if all
    /// four are taken.
    pub fn add_mic(&mut self, mic: Mic, records: &Records, guest: Difficulty) -> bool {
        let Some(slot) = (0..4).find(|s| !self.cards.iter().any(|c| c.slot == *s)) else {
            return false;
        };
        self.add_card(slot, records, guest);
        self.mics.push((slot, mic));
        true
    }

    pub fn has_mic(&self, device_id: u32) -> bool {
        self.mics.iter().any(|(_, m)| m.info.id == device_id)
    }

    /// A mic was unplugged: its card goes.
    pub fn remove_mic(&mut self, device_id: u32) {
        let Some(at) = self.mics.iter().position(|(_, m)| m.info.id == device_id) else {
            return;
        };
        let (slot, _) = self.mics.remove(at);
        self.cards.retain(|c| c.slot != slot);
        if matches!(self.focus, Focus::Card(s, _) if s == slot) {
            self.focus = Focus::Start;
        }
        if self.dialog.as_ref().is_some_and(|d| d.slot == slot) {
            self.dialog = None;
        }
    }

    pub fn is_animating(&self) -> bool {
        // The level bars move.
        !self.mics.is_empty()
    }

    fn card(&self, slot: usize) -> Option<&Card> {
        self.cards.iter().find(|c| c.slot == slot)
    }

    fn singing(&self) -> Vec<usize> {
        self.cards
            .iter()
            .filter(|c| c.seat != Seat::Out)
            .map(|c| c.slot)
            .collect()
    }

    /// The part a card sings: chosen, or the default for its place.
    fn part_of(&self, slot: usize) -> usize {
        let singing = self.singing();
        let card = self.card(slot);
        if let Some(part) = card.and_then(|c| c.part) {
            return part;
        }
        let at = singing.iter().position(|s| *s == slot).unwrap_or(0);
        default_part(at, singing.len())
    }

    fn difficulty_of(&self, card: &Card, records: &Records) -> Difficulty {
        match card.seat {
            Seat::Profile(id) => records
                .profile(id)
                .map_or(card.guest_difficulty, |p| p.difficulty),
            Seat::Guest | Seat::Out => card.guest_difficulty,
        }
    }

    /// Everyone to choose from, in order: profiles by name, Guest, Sitting out.
    fn roster(records: &Records) -> Vec<Seat> {
        records
            .profiles_by_name()
            .into_iter()
            .map(|p| Seat::Profile(p.id))
            .chain([Seat::Guest, Seat::Out])
            .collect()
    }

    fn turn(&mut self, slot: usize, by: isize, records: &Records) {
        let roster = PlayersScreen::roster(records);
        let Some(card) = self.card(slot) else { return };
        let here = roster.iter().position(|s| *s == card.seat).unwrap_or(0) as isize;
        let n = roster.len() as isize;
        for k in 1..=n {
            let seat = roster[(here + by * k).rem_euclid(n) as usize];
            let used = matches!(seat, Seat::Profile(_))
                && self.cards.iter().any(|c| c.slot != slot && c.seat == seat);
            if !used {
                if let Some(card) = self.cards.iter_mut().find(|c| c.slot == slot) {
                    card.seat = seat;
                }
                return;
            }
        }
    }

    pub fn update(
        &mut self,
        presses: &[Press],
        typed: &str,
        from_keyboard: bool,
        records: &mut Records,
        writer: &Writer,
    ) -> PlayersNext {
        self.from_keyboard = from_keyboard;
        for (slot, mic) in &mut self.mics {
            self.heard.clear();
            mic.take(&mut self.heard);
            let level = mic.level();
            if let Some(card) = self.cards.iter_mut().find(|c| c.slot == *slot) {
                card.level = level;
            }
        }
        if self.dialog.is_some() {
            for c in typed.chars().filter(|c| !c.is_control()) {
                self.type_char(c, false);
            }
        }
        for press in presses {
            let next = if self.dialog.is_some() {
                self.on_dialog(press.action, from_keyboard, records, writer);
                PlayersNext::Stay
            } else {
                self.on_cards(*press, records, writer)
            };
            if next != PlayersNext::Stay {
                return next;
            }
        }
        // A control that went away (a card now sitting out has no rows).
        if let Focus::Card(slot, spot) = self.focus
            && !self
                .targets()
                .iter()
                .any(|(f, _)| *f == Focus::Card(slot, spot))
        {
            self.focus = if self.card(slot).is_some() {
                Focus::Card(slot, Spot::Next)
            } else {
                Focus::Start
            };
        }
        PlayersNext::Stay
    }

    fn on_cards(&mut self, press: Press, records: &mut Records, writer: &Writer) -> PlayersNext {
        match press.action {
            Action::Back => return PlayersNext::Back,
            Action::Pause => return PlayersNext::Start,
            Action::Random => {
                let slot = match self.focus {
                    Focus::Card(slot, _) => Some(slot),
                    _ => self.cards.first().map(|c| c.slot),
                };
                if let Some(slot) = slot {
                    self.dialog = Some(Dialog {
                        slot,
                        name: String::new(),
                        key: 0,
                        problem: None,
                    });
                }
            }
            Action::PreviousTab | Action::NextTab => {
                let forward = press.action == Action::NextTab;
                let spot = match self.focus {
                    Focus::Card(_, spot) => spot,
                    _ => Spot::Next,
                };
                let from = match self.focus {
                    Focus::Card(slot, _) => slot as isize,
                    _ if forward => -1,
                    _ => 4,
                };
                let next = self
                    .cards
                    .iter()
                    .map(|c| c.slot)
                    .filter(|&s| {
                        if forward {
                            s as isize > from
                        } else {
                            (s as isize) < from
                        }
                    })
                    .min_by_key(|&s| (s as isize - from).abs());
                if let Some(slot) = next {
                    let wanted = Focus::Card(slot, spot);
                    self.focus = if self.targets().iter().any(|(f, _)| *f == wanted) {
                        wanted
                    } else {
                        Focus::Card(slot, Spot::Next)
                    };
                }
            }
            Action::Confirm => match self.focus {
                Focus::Back => return PlayersNext::Back,
                Focus::Start => return PlayersNext::Start,
                Focus::Card(slot, Spot::Previous) => self.turn(slot, -1, records),
                Focus::Card(slot, Spot::Next) => self.turn(slot, 1, records),
                Focus::Card(slot, Spot::Part) => {
                    let part = 1 - self.part_of(slot).min(1);
                    if let Some(card) = self.cards.iter_mut().find(|c| c.slot == slot) {
                        card.part = Some(part);
                    }
                }
                Focus::Card(slot, Spot::Level) => self.harder(slot, records, writer),
            },
            action => {
                if let Some(direction) = action.direction() {
                    self.move_focus(direction);
                }
            }
        }
        PlayersNext::Stay
    }

    /// The next difficulty, round again after Hard. A profile keeps it.
    fn harder(&mut self, slot: usize, records: &mut Records, writer: &Writer) {
        let Some(card) = self.cards.iter_mut().find(|c| c.slot == slot) else {
            return;
        };
        let next = |d: Difficulty| match d {
            Difficulty::Easy => Difficulty::Medium,
            Difficulty::Medium => Difficulty::Hard,
            Difficulty::Hard => Difficulty::Easy,
        };
        match card.seat {
            Seat::Profile(id) => {
                if let Some(profile) = records.profiles.iter_mut().find(|p| p.id == id) {
                    profile.difficulty = next(profile.difficulty);
                    writer.send(Write::Profile(profile.clone()));
                }
            }
            Seat::Guest | Seat::Out => card.guest_difficulty = next(card.guest_difficulty),
        }
    }

    fn move_focus(&mut self, direction: Direction) {
        let targets = self.targets();
        let rects: Vec<Rect> = targets.iter().map(|(_, r)| *r).collect();
        let Some(here) = targets.iter().position(|(f, _)| *f == self.focus) else {
            self.focus = targets.first().map_or(Focus::Start, |(f, _)| *f);
            return;
        };
        if let Some(to) = focus::nearest(&rects, here, direction) {
            self.focus = targets[to].0;
        }
    }

    fn type_char(&mut self, c: char, on_screen: bool) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        if dialog.name.chars().count() >= MAX_NAME {
            return;
        }
        if c == ' ' && (dialog.name.is_empty() || dialog.name.ends_with(' ')) {
            return;
        }
        // The on-screen keys are capitals: a name starts with one, and
        // each word after a space or a dash.
        let c = if on_screen && !(dialog.name.is_empty() || dialog.name.ends_with([' ', '-'])) {
            c.to_lowercase().next().unwrap_or(c)
        } else {
            c
        };
        dialog.name.push(c);
        dialog.problem = None;
    }

    fn on_dialog(
        &mut self,
        action: Action,
        from_keyboard: bool,
        records: &mut Records,
        writer: &Writer,
    ) {
        let keys = name_keys();
        let rects = self.key_rects();
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        match action {
            // On a real keyboard, Enter is done and Escape cancels; the
            // keys are for controllers.
            Action::Confirm if from_keyboard => self.finish(records, writer),
            Action::Back if from_keyboard => self.dialog = None,
            Action::Confirm => match keys.get(dialog.key).map(|k| k.0) {
                Some(Key::Letter(c)) => self.type_char(c, true),
                Some(Key::Space) => self.type_char(' ', true),
                Some(Key::Delete) => {
                    dialog.name.pop();
                    dialog.problem = None;
                }
                Some(Key::Done) => self.finish(records, writer),
                None => {}
            },
            Action::Back if dialog.name.is_empty() => self.dialog = None,
            Action::Back | Action::Erase => {
                dialog.name.pop();
                dialog.problem = None;
            }
            Action::Search => self.type_char(' ', true),
            Action::Pause => self.finish(records, writer),
            action => {
                if let Some(direction) = action.direction()
                    && let Some(to) = focus::nearest(&rects, dialog.key, direction)
                {
                    dialog.key = to;
                }
            }
        }
    }

    /// Makes the profile and puts it on the card, unless the name won't do.
    fn finish(&mut self, records: &mut Records, writer: &Writer) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        if let Some(problem) = records.name_problem(&dialog.name) {
            dialog.problem = Some(problem);
            return;
        }
        let profile = records.new_profile(&dialog.name, avatars::COUNT);
        let seat = Seat::Profile(profile.id);
        writer.send(Write::Profile(profile.clone()));
        records.profiles.push(profile);
        let slot = dialog.slot;
        self.dialog = None;
        if let Some(card) = self.cards.iter_mut().find(|c| c.slot == slot) {
            card.seat = seat;
        }
    }

    /// Who sings, and the mics. The line-up is remembered for next time.
    pub fn into_lineup(self, records: &mut Records, writer: &Writer) -> Lineup {
        let mut seats = [None; 4];
        for card in &self.cards {
            if let Some(place) = seats.get_mut(card.slot) {
                *place = Some(card.seat);
            }
        }
        records.lineup = seats;
        writer.send(Write::Lineup(seats));
        let parts: Vec<(usize, usize)> = self
            .cards
            .iter()
            .map(|c| (c.slot, self.part_of(c.slot)))
            .collect();
        let mut singers = Vec::new();
        let mut benched = Vec::new();
        for (slot, mic) in self.mics {
            let Some(card) = self.cards.iter().find(|c| c.slot == slot) else {
                benched.push((slot, mic));
                continue;
            };
            let name = match card.seat {
                Seat::Out => {
                    benched.push((slot, mic));
                    continue;
                }
                Seat::Guest => strings::GUEST.to_owned(),
                Seat::Profile(id) => records
                    .profile(id)
                    .map_or_else(|| strings::GUEST.to_owned(), |p| p.name.clone()),
            };
            let difficulty = match card.seat {
                Seat::Profile(id) => records
                    .profile(id)
                    .map_or(card.guest_difficulty, |p| p.difficulty),
                _ => card.guest_difficulty,
            };
            singers.push(SingerSetup {
                slot,
                mic,
                name,
                difficulty,
                part: parts
                    .iter()
                    .find(|(s, _)| *s == slot)
                    .map_or(0, |(_, p)| *p),
            });
        }
        Lineup {
            singers,
            seats,
            benched,
        }
    }
}

// Layout, in design units from the last frame's size.
impl PlayersScreen {
    fn card_rect(&self, slot: usize) -> Rect {
        let l = &self.theme.lineup;
        let width = (self.size.0 - 2.0 * l.padding - 3.0 * l.card_gap) / 4.0;
        Rect::new(
            l.padding + slot as f32 * (width + l.card_gap),
            l.cards_top,
            width,
            l.card_height,
        )
    }

    /// Top of the name row, the note, the rows and the level bar of a card.
    fn card_rows(&self, card: Rect) -> (f32, f32, f32) {
        let l = &self.theme.lineup;
        let avatar_y = card.y + l.head_height + l.avatar_top;
        let name_y = avatar_y + l.avatar_size + l.name_top;
        let note_y = name_y + l.arrow_size;
        let rows_y = note_y + (l.note_size * 1.4).ceil() + l.rows_top;
        (name_y, note_y, rows_y)
    }

    /// Every control that can have focus, with its rect.
    fn targets(&self) -> Vec<(Focus, Rect)> {
        let l = &self.theme.lineup;
        let mut out = Vec::new();
        for card in &self.cards {
            let r = self.card_rect(card.slot);
            let (name_y, _, rows_y) = self.card_rows(r);
            let inner = r.x + l.head_padding;
            let inner_w = r.w - 2.0 * l.head_padding;
            out.push((
                Focus::Card(card.slot, Spot::Previous),
                Rect::new(inner, name_y, l.arrow_size, l.arrow_size),
            ));
            out.push((
                Focus::Card(card.slot, Spot::Next),
                Rect::new(
                    inner + inner_w - l.arrow_size,
                    name_y,
                    l.arrow_size,
                    l.arrow_size,
                ),
            ));
            if card.seat != Seat::Out {
                let mut y = rows_y;
                if self.song.duet {
                    out.push((
                        Focus::Card(card.slot, Spot::Part),
                        Rect::new(inner, y, inner_w, l.row_height),
                    ));
                    y += l.row_height + l.row_gap;
                }
                out.push((
                    Focus::Card(card.slot, Spot::Level),
                    Rect::new(inner, y, inner_w, l.row_height),
                ));
            }
        }
        let (back, start) = self.footer_buttons();
        out.push((Focus::Back, back));
        out.push((Focus::Start, start));
        out
    }

    fn footer_buttons(&self) -> (Rect, Rect) {
        let l = &self.theme.lineup;
        let y = self.size.1 - l.footer_height + l.footer_top;
        // Widths from the label sizes: close enough for focus, and drawing
        // uses the real widths.
        let back_w = l.back_size * 7.0 + 2.0 * l.back_padding;
        let start_w = l.start_size * 3.0 + 2.0 * l.start_padding;
        (
            Rect::new(l.padding, y, back_w, l.button_height),
            Rect::new(
                self.size.0 - l.padding - start_w,
                y,
                start_w,
                l.button_height,
            ),
        )
    }

    fn dialog_rect(&self) -> Rect {
        let l = &self.theme.lineup;
        let s = &self.theme.songs;
        let keys_h = 5.0 * s.key_height + 4.0 * s.key_gap;
        let h = 2.0 * l.dialog_padding
            + (l.dialog_title_size * 1.3).ceil()
            + (l.dialog_help_size * 1.4).ceil()
            + l.field_gap
            + l.field_height
            + l.field_gap
            + keys_h;
        let w = l.dialog_width.min(self.size.0 - 2.0 * l.padding);
        Rect::new(
            (self.size.0 - w) / 2.0,
            (self.size.1 - l.footer_height - h) / 2.0,
            w,
            h,
        )
    }

    fn key_rects(&self) -> Vec<Rect> {
        let l = &self.theme.lineup;
        let s = &self.theme.songs;
        let d = self.dialog_rect();
        let columns = l.keyboard_columns.max(1) as f32;
        let inner = d.w - 2.0 * l.dialog_padding;
        let key_w = (inner - s.key_gap * (columns - 1.0)) / columns;
        let top = d.y + d.h - l.dialog_padding - (5.0 * s.key_height + 4.0 * s.key_gap);
        name_keys()
            .into_iter()
            .map(|(_, row, col, span)| {
                Rect::new(
                    d.x + l.dialog_padding + col as f32 * (key_w + s.key_gap),
                    top + row as f32 * (s.key_height + s.key_gap),
                    span as f32 * key_w + (span as f32 - 1.0) * s.key_gap,
                    s.key_height,
                )
            })
            .collect()
    }
}

// Drawing.
impl PlayersScreen {
    pub fn draw(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        symbols: Symbols,
        covers: &mut Covers,
        records: &Records,
    ) {
        self.size = (list.width, list.height);
        text.set_family(&self.theme.font);
        let ui = &self.theme.ui;
        list.rect(0.0, 0.0, list.width, list.height, &Shape::filled(ui.ground));
        let mut uploads = Vec::new();
        self.draw_header(list, text, covers, &mut uploads);
        for slot in 0..4 {
            match self.card(slot).cloned() {
                Some(card) => self.draw_card(list, text, covers, &mut uploads, &card, records),
                None => self.draw_empty(list, text, slot),
            }
        }
        self.draw_footer(list, text, symbols);
        if self.dialog.is_some() {
            self.draw_dialog(list, text, symbols, records);
        }
        list.cover_uploads.extend(uploads);
    }

    fn draw_header(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        covers: &mut Covers,
        uploads: &mut Vec<crate::gpu::draw::CoverUpload>,
    ) {
        let theme = &self.theme;
        let l = &theme.lineup;
        let ui = &theme.ui;
        let title = self.cache.get(
            text,
            strings::WHO_SINGS,
            TextStyle::new(l.title_size, l.title_weight),
        );
        let title_y = l.title_top + (l.song_cover - title.height) / 2.0;
        text.draw(list, title, l.padding, title_y, |_| ui.text);

        let cover_x = list.width - l.padding - l.song_cover;
        let cover = Rect::new(cover_x, l.title_top, l.song_cover, l.song_cover);
        let slot = self
            .song
            .cover
            .as_ref()
            .and_then(|c| covers.slot(&Picture::Cover(c.clone()), uploads));
        match slot {
            Some(slot) => list.cover(
                (cover.x, cover.y, cover.w, cover.h),
                slot,
                l.song_cover_radius,
                1.0,
            ),
            None => list.rect(
                cover.x,
                cover.y,
                cover.w,
                cover.h,
                &Shape::rounded(ui.card, l.song_cover_radius),
            ),
        }
        let room = list.width / 2.5;
        let sub = if self.song.duet {
            format!("{}, {}", self.song.artist, strings::DUET.to_lowercase())
        } else {
            self.song.artist.clone()
        };
        let right = cover_x - l.header_gap;
        let name = self.cache.fitted(
            text,
            &self.song.title,
            TextStyle::new(l.song_size, l.song_weight),
            room,
        );
        let (name_w, name_h) = (name.width, name.height);
        let mid = cover.y + cover.h / 2.0;
        text.draw(list, name, right - name_w, mid - name_h, |_| ui.text);
        let sub = self.cache.fitted(
            text,
            &sub,
            TextStyle::new(l.song_sub_size, l.note_weight),
            room,
        );
        text.draw(list, sub, right - sub.width, mid, |_| ui.text_soft);
    }

    fn draw_card(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        covers: &mut Covers,
        uploads: &mut Vec<crate::gpu::draw::CoverUpload>,
        card: &Card,
        records: &Records,
    ) {
        let r = self.card_rect(card.slot);
        let (name_y, note_y, rows_y) = self.card_rows(r);
        let part = self.part_of(card.slot);
        let difficulty = self.difficulty_of(card, records);
        let focus = self.focus;
        let theme = &self.theme;
        let l = &theme.lineup;
        let ui = &theme.ui;
        let slot = card.slot.min(3);
        let color = theme.players.colors[slot];
        let ink = theme.players.on_color;

        // The card, and its head in the player's colour, square at the bottom.
        list.rect(r.x, r.y, r.w, r.h, &Shape::rounded(ui.card, ui.card_radius));
        list.rect(
            r.x,
            r.y,
            r.w,
            l.head_height,
            &Shape::rounded(color, ui.card_radius),
        );
        list.rect(
            r.x,
            r.y + l.head_height - ui.card_radius,
            r.w,
            ui.card_radius,
            &Shape::filled(color),
        );
        let mid = r.y + l.head_height / 2.0;
        list.marker(
            (r.x + l.head_padding + l.head_icon / 2.0, mid),
            l.head_icon,
            MarkerShape::for_slot(slot),
            ink,
            0.0,
            Rgba::TRANSPARENT,
        );
        let tag = self.cache.get(
            text,
            &strings::player(slot),
            TextStyle::new(l.head_size, l.head_weight),
        );
        text.draw(
            list,
            tag,
            r.x + l.head_padding + l.head_icon + l.head_gap,
            mid - tag.height / 2.0,
            |_| ink,
        );
        let mic = self.cache.get(
            text,
            &strings::mic_number(slot + 1),
            TextStyle::new(l.mic_size, l.mic_weight),
        );
        text.draw(
            list,
            mic,
            r.x + r.w - l.head_padding - mic.width,
            mid - mic.height / 2.0,
            |_| ink,
        );

        // The picture in a ring of the player's colour.
        let size = l.avatar_size;
        let ax = r.x + (r.w - size) / 2.0;
        let ay = r.y + l.head_height + l.avatar_top;
        let outer = size + 2.0 * l.avatar_ring;
        let ring_radius = l.avatar_radius * outer / size;
        list.rect(
            ax - l.avatar_ring,
            ay - l.avatar_ring,
            outer,
            outer,
            &Shape::rounded(color, ring_radius),
        );
        let picture = match card.seat {
            Seat::Profile(id) => records
                .profile(id)
                .map_or(Picture::Guest, |p| Picture::Avatar(p.avatar)),
            Seat::Guest | Seat::Out => Picture::Guest,
        };
        let opacity = if card.seat == Seat::Out {
            l.out_opacity
        } else {
            1.0
        };
        list.rect(
            ax,
            ay,
            size,
            size,
            &Shape::rounded(ui.ground, l.avatar_radius),
        );
        if let Some(slot) = covers.slot(&picture, uploads) {
            list.cover((ax, ay, size, size), slot, l.avatar_radius, opacity);
        }

        // The name between its arrows, and the note under it.
        let inner = r.x + l.head_padding;
        let inner_w = r.w - 2.0 * l.head_padding;
        for (spot, x) in [
            (Spot::Previous, inner),
            (Spot::Next, inner + inner_w - l.arrow_size),
        ] {
            let rect = Rect::new(x, name_y, l.arrow_size, l.arrow_size);
            if focus == Focus::Card(card.slot, spot) {
                widgets::focus_ring(list, theme, rect, l.arrow_radius, 1.0);
            }
            list.rect(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                &Shape::rounded(l.fill, l.arrow_radius),
            );
            draw_chevron(list, rect, spot == Spot::Next, l.arrow_line, ui.text);
        }
        let name = match card.seat {
            Seat::Profile(id) => records
                .profile(id)
                .map_or(strings::GUEST, |p| p.name.as_str()),
            Seat::Guest => strings::GUEST,
            Seat::Out => strings::SITTING_OUT,
        };
        let room = inner_w - 2.0 * l.arrow_size - 2.0 * l.row_gap;
        let block = self
            .cache
            .fitted(text, name, TextStyle::new(l.name_size, l.name_weight), room);
        let name_ink = if card.seat == Seat::Out {
            ui.text_soft
        } else {
            ui.text
        };
        text.draw(
            list,
            block,
            r.x + (r.w - block.width) / 2.0,
            name_y + (l.arrow_size - block.height) / 2.0,
            |_| name_ink,
        );
        let note = match card.seat {
            Seat::Profile(id) => records.best(id, &self.song.hash).map_or_else(
                || strings::FIRST_TIME.to_owned(),
                |p| strings::best_here(p.score),
            ),
            Seat::Guest => strings::SCORE_NOT_SAVED.to_owned(),
            Seat::Out => strings::MIC_IGNORED.to_owned(),
        };
        let block = self.cache.fitted(
            text,
            &note,
            TextStyle::new(l.note_size, l.note_weight),
            inner_w,
        );
        text.draw(list, block, r.x + (r.w - block.width) / 2.0, note_y, |_| {
            ui.text_soft
        });

        // "Sings" for duets, and "Difficulty".
        let mut y = rows_y;
        if card.seat != Seat::Out {
            let mut rows: Vec<(Spot, &str, String)> = Vec::new();
            if self.song.duet {
                rows.push((Spot::Part, strings::SINGS, strings::part(part as u8 + 1)));
            }
            rows.push((
                Spot::Level,
                strings::DIFFICULTY,
                difficulty_name(difficulty).to_owned(),
            ));
            for (spot, label, value) in rows {
                let rect = Rect::new(inner, y, inner_w, l.row_height);
                if focus == Focus::Card(card.slot, spot) {
                    widgets::focus_ring(list, theme, rect, l.arrow_radius, 1.0);
                }
                list.rect(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    &Shape::rounded(l.fill, l.arrow_radius),
                );
                let row_mid = y + l.row_height / 2.0;
                let block = self
                    .cache
                    .get(text, label, TextStyle::new(l.row_size, l.row_weight));
                text.draw(
                    list,
                    block,
                    rect.x + l.row_padding,
                    row_mid - block.height / 2.0,
                    |_| ui.text_soft,
                );
                let block =
                    self.cache
                        .get(text, &value, TextStyle::new(l.row_size, l.row_value_weight));
                text.draw(
                    list,
                    block,
                    rect.x + rect.w - l.row_padding - block.width,
                    row_mid - block.height / 2.0,
                    |_| ui.text,
                );
                y += l.row_height + l.row_gap;
            }
            y -= l.row_gap;
        }

        // The mic's level.
        let bar_y = y + l.level_top;
        let h = l.level_height;
        list.rect(
            inner,
            bar_y,
            inner_w,
            h,
            &Shape::rounded(l.level_track, h / 2.0),
        );
        let level = if card.seat == Seat::Out {
            0.0
        } else {
            card.level.clamp(0.0, 1.0)
        };
        if level > 0.0 {
            let w = (inner_w * level).max(h);
            list.rect(inner, bar_y, w, h, &Shape::rounded(color, h / 2.0));
        }
    }

    fn draw_empty(&mut self, list: &mut DrawList, text: &mut Text, slot: usize) {
        let r = self.card_rect(slot);
        let theme = &self.theme;
        let l = &theme.lineup;
        let ui = &theme.ui;
        draw_dashed(
            list,
            r,
            ui.card_radius,
            l.empty_line,
            l.empty_dash,
            l.empty_border,
        );
        let tag = self.cache.get(
            text,
            &strings::player(slot),
            TextStyle::new(l.empty_tag_size, l.head_weight),
        );
        let tag_h = tag.height;
        let help_h = (l.empty_size * 1.25).ceil();
        let total = l.empty_icon + l.empty_gap + tag_h + l.empty_gap + help_h;
        let mut y = r.y + (r.h - total) / 2.0;
        let color = theme.players.colors[slot.min(3)];
        list.marker(
            (r.x + r.w / 2.0, y + l.empty_icon / 2.0),
            l.empty_icon,
            MarkerShape::for_slot(slot),
            color,
            0.0,
            Rgba::TRANSPARENT,
        );
        y += l.empty_icon + l.empty_gap;
        text.draw(list, tag, r.x + (r.w - tag.width) / 2.0, y, |_| ui.text);
        y += tag_h + l.empty_gap;
        let help = self.cache.fitted(
            text,
            strings::PLUG_IN_MIC,
            TextStyle::new(l.empty_size, l.note_weight),
            r.w - 2.0 * l.head_padding,
        );
        text.draw(list, help, r.x + (r.w - help.width) / 2.0, y, |_| {
            ui.text_soft
        });
    }

    fn draw_footer(&mut self, list: &mut DrawList, text: &mut Text, symbols: Symbols) {
        let singing = self.singing().len();
        let theme = &self.theme;
        let l = &theme.lineup;
        let ui = &theme.ui;
        let top = list.height - l.footer_height;
        list.rect(
            0.0,
            top,
            list.width,
            l.footer_height,
            &Shape::filled(ui.bar),
        );
        if let Some(line) = ui.bar_top_line.0 {
            list.rect(
                0.0,
                top,
                list.width,
                theme.widgets.bar_line,
                &Shape::filled(line),
            );
        }
        let (back, start) = self.footer_buttons();
        let dialog_open = self.dialog.is_some();
        let label = self.cache.get(
            text,
            strings::BACK_TO_SONGS,
            TextStyle::new(l.back_size, l.back_weight),
        );
        let back = Rect::new(back.x, back.y, label.width + 2.0 * l.back_padding, back.h);
        widgets::button(
            list,
            text,
            theme,
            back,
            label,
            ButtonKind::Secondary,
            !dialog_open && self.focus == Focus::Back,
            1.0,
        );
        let label = self.cache.get(
            text,
            strings::START,
            TextStyle::new(l.start_size, l.start_weight),
        );
        let w = label.width + 2.0 * l.start_padding;
        let start = Rect::new(start.x + start.w - w, start.y, w, start.h);
        widgets::button(
            list,
            text,
            theme,
            start,
            label,
            ButtonKind::Primary,
            !dialog_open && self.focus == Focus::Start,
            1.0,
        );
        let count = self.cache.get(
            text,
            &strings::singers(singing),
            TextStyle::new(l.count_size, l.count_weight),
        );
        let cx = start.x - l.card_gap - count.width;
        text.draw(
            list,
            count,
            cx,
            start.y + (start.h - count.height) / 2.0,
            |_| ui.text_soft,
        );
        let hints = match (dialog_open, self.from_keyboard) {
            (false, _) => &mut self.hints,
            (true, false) => &mut self.dialog_hints,
            (true, true) => &mut self.typing_hints,
        };
        hints.draw_row(
            list,
            text,
            theme,
            symbols,
            (l.padding, list.height - l.hints_mid),
        );
    }

    fn draw_dialog(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        _symbols: Symbols,
        _records: &Records,
    ) {
        let keys = name_keys();
        let rects = self.key_rects();
        let d = self.dialog_rect();
        let theme = &self.theme;
        let l = &theme.lineup;
        let s = &theme.songs;
        let ui = &theme.ui;
        let Some(dialog) = &self.dialog else { return };
        let footer_top = list.height - l.footer_height;
        list.rect(0.0, 0.0, list.width, footer_top, &Shape::filled(l.dim));
        list.rect(d.x, d.y, d.w, d.h, &Shape::rounded(ui.card, ui.card_radius));
        let x = d.x + l.dialog_padding;
        let mut y = d.y + l.dialog_padding;
        let title = self.cache.get(
            text,
            strings::NEW_SINGER,
            TextStyle::new(l.dialog_title_size, l.title_weight),
        );
        text.draw(list, title, x, y, |_| ui.text);
        y += (l.dialog_title_size * 1.3).ceil();
        let (help, ink) = match dialog.problem {
            Some(NameProblem::Taken) => (strings::NAME_TAKEN, l.problem),
            _ => (strings::NAME_HELP, ui.text_soft),
        };
        let block = self.cache.get(
            text,
            help,
            TextStyle::new(l.dialog_help_size, l.note_weight),
        );
        text.draw(list, block, x, y, |_| ink);
        y += (l.dialog_help_size * 1.4).ceil() + l.field_gap;

        let field = Rect::new(x, y, d.w - 2.0 * l.dialog_padding, l.field_height);
        list.rect(
            field.x,
            field.y,
            field.w,
            field.h,
            &Shape::rounded(l.fill, l.arrow_radius),
        );
        let mid = field.y + field.h / 2.0;
        let mut caret_x = field.x + l.row_padding;
        if !dialog.name.is_empty() {
            let block = self.cache.get(
                text,
                &dialog.name,
                TextStyle::new(l.field_size, l.name_weight),
            );
            text.draw(list, block, caret_x, mid - block.height / 2.0, |_| ui.text);
            caret_x += block.width + l.caret_width;
        }
        let caret_h = l.field_size * 1.1;
        list.rect(
            caret_x,
            mid - caret_h / 2.0,
            l.caret_width,
            caret_h,
            &Shape::filled(ui.text),
        );

        for (i, ((key, ..), rect)) in keys.iter().zip(&rects).enumerate() {
            if i == dialog.key {
                widgets::focus_ring(list, theme, *rect, s.key_radius, 1.0);
            }
            list.rect(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                &Shape::rounded(s.key_fill, s.key_radius),
            );
            let (label, size) = match key {
                Key::Letter(c) => (c.to_string(), s.key_size),
                Key::Space => (strings::SPACE.to_owned(), s.key_wide_size),
                Key::Delete => (strings::DELETE.to_owned(), s.key_wide_size),
                Key::Done => (strings::DONE.to_owned(), s.key_wide_size),
            };
            let block = self
                .cache
                .get(text, &label, TextStyle::new(size, s.key_weight));
            widgets::centred(list, text, block, *rect, ui.text);
        }
    }
}

fn difficulty_name(difficulty: Difficulty) -> &'static str {
    match difficulty {
        Difficulty::Easy => strings::DIFFICULTY_EASY,
        Difficulty::Medium => strings::DIFFICULTY_MEDIUM,
        Difficulty::Hard => strings::DIFFICULTY_HARD,
    }
}

/// "<" or ">" in the middle of `rect`.
fn draw_chevron(list: &mut DrawList, rect: Rect, right: bool, line: f32, ink: Rgba) {
    let (cx, cy) = rect.centre();
    let w = rect.w * 0.12;
    let h = rect.h * 0.18;
    let (tip, back) = if right {
        (cx + w, cx - w)
    } else {
        (cx - w, cx + w)
    };
    list.segment((back, cy - h), (tip, cy), line, ink);
    list.segment((tip, cy), (back, cy + h), line, ink);
}

/// A dashed outline along the straight sides of a rounded rectangle, with
/// the corners drawn as short solid arcs' worth of dash.
fn draw_dashed(list: &mut DrawList, r: Rect, radius: f32, line: f32, dash: f32, ink: Rgba) {
    let gap = dash * 0.75;
    let mut along = |from: (f32, f32), to: (f32, f32)| {
        let length = ((to.0 - from.0).powi(2) + (to.1 - from.1).powi(2)).sqrt();
        let n = ((length + gap) / (dash + gap)).floor().max(1.0);
        let step = length / n;
        let (dx, dy) = ((to.0 - from.0) / length, (to.1 - from.1) / length);
        for k in 0..n as usize {
            let a = k as f32 * step + (step - dash.min(step)) / 2.0;
            let b = a + dash.min(step);
            list.segment(
                (from.0 + dx * a, from.1 + dy * a),
                (from.0 + dx * b, from.1 + dy * b),
                line,
                ink,
            );
        }
    };
    let half = line / 2.0;
    along((r.x + radius, r.y + half), (r.x + r.w - radius, r.y + half));
    along(
        (r.x + radius, r.y + r.h - half),
        (r.x + r.w - radius, r.y + r.h - half),
    );
    along((r.x + half, r.y + radius), (r.x + half, r.y + r.h - radius));
    along(
        (r.x + r.w - half, r.y + radius),
        (r.x + r.w - half, r.y + r.h - radius),
    );
    // Each corner as an outline-only rounded square, clipped to its corner.
    let ring = Shape::rounded(Rgba::TRANSPARENT, radius).with_outline(line, ink);
    for (cx, cy) in [
        (r.x, r.y),
        (r.x + r.w - radius, r.y),
        (r.x, r.y + r.h - radius),
        (r.x + r.w - radius, r.y + r.h - radius),
    ] {
        list.set_clip(Some((cx, cy, radius, radius)));
        list.rect(r.x, r.y, r.w, r.h, &ring);
    }
    list.set_clip(None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn song(duet: bool) -> LibrarySong {
        LibrarySong {
            hash: "song".to_owned(),
            path: PathBuf::from("/s.txt"),
            title: "Windows of Gold".to_owned(),
            artist: "Mara & Theo".to_owned(),
            year: None,
            genre: None,
            language: None,
            edition: None,
            tags: None,
            duet,
            audio: None,
            has_video: false,
            cover: None,
            preview_s: 0.0,
            reading: None,
            file_size: 0,
            file_mtime_ms: 0,
        }
    }

    fn records() -> Records {
        let mut r = Records::default();
        for name in ["Mika", "Jo"] {
            let p = r.new_profile(name, avatars::COUNT);
            r.profiles.push(p);
        }
        r.lineup = [
            Some(Seat::Profile(2)),
            Some(Seat::Profile(2)),
            Some(Seat::Out),
            None,
        ];
        r
    }

    fn screen(slots: &[usize], duet: bool, records: &Records) -> PlayersScreen {
        PlayersScreen::without_mics(
            Theme::clean(),
            song(duet),
            slots,
            records,
            Difficulty::Medium,
        )
    }

    fn press(s: &mut PlayersScreen, action: Action, records: &mut Records) -> PlayersNext {
        s.update(
            &[Press {
                action,
                repeat: false,
            }],
            "",
            false,
            records,
            &Writer::none(),
        )
    }

    #[test]
    fn the_last_lineup_is_preselected_once_per_profile() {
        let r = records();
        let s = screen(&[0, 1, 2, 3], false, &r);
        let seats: Vec<Seat> = s.cards.iter().map(|c| c.seat).collect();
        assert_eq!(
            seats,
            [Seat::Profile(2), Seat::Guest, Seat::Out, Seat::Guest]
        );
        assert_eq!(s.singing(), [0, 1, 3]);
    }

    #[test]
    fn arrows_skip_profiles_on_other_cards() {
        let mut r = records();
        let mut s = screen(&[0, 1], false, &r);
        // Card 1 is a guest; Jo (2) is on card 0. Next: Sitting out, then
        // Jo is taken so Mika.
        s.focus = Focus::Card(1, Spot::Next);
        press(&mut s, Action::Confirm, &mut r);
        assert_eq!(s.card(1).map(|c| c.seat), Some(Seat::Out));
        press(&mut s, Action::Confirm, &mut r);
        assert_eq!(s.card(1).map(|c| c.seat), Some(Seat::Profile(1)));
        press(&mut s, Action::Confirm, &mut r);
        assert_eq!(s.card(1).map(|c| c.seat), Some(Seat::Guest));
    }

    #[test]
    fn parts_default_and_flip() {
        let mut r = records();
        let mut s = screen(&[0, 1, 3], true, &r);
        // Slot 2 isn't connected; three singers: P1 part 1, P2 part 1, P4
        // part 2.
        assert_eq!([s.part_of(0), s.part_of(1), s.part_of(3)], [0, 0, 1]);
        s.focus = Focus::Card(1, Spot::Part);
        press(&mut s, Action::Confirm, &mut r);
        assert_eq!(s.part_of(1), 1);
        // Down from the name goes to "Sings", then "Difficulty".
        s.focus = Focus::Card(0, Spot::Next);
        press(&mut s, Action::Down, &mut r);
        assert_eq!(s.focus, Focus::Card(0, Spot::Part));
        press(&mut s, Action::Down, &mut r);
        assert_eq!(s.focus, Focus::Card(0, Spot::Level));
        // RB: the same row on the next card.
        press(&mut s, Action::NextTab, &mut r);
        assert_eq!(s.focus, Focus::Card(1, Spot::Level));
    }

    #[test]
    fn a_profile_keeps_its_difficulty() {
        let mut r = records();
        let mut s = screen(&[0, 1], false, &r);
        s.focus = Focus::Card(0, Spot::Level);
        press(&mut s, Action::Confirm, &mut r);
        assert_eq!(r.profile(2).map(|p| p.difficulty), Some(Difficulty::Hard));
        s.focus = Focus::Card(1, Spot::Level);
        press(&mut s, Action::Confirm, &mut r);
        press(&mut s, Action::Confirm, &mut r);
        assert_eq!(
            s.card(1).map(|c| c.guest_difficulty),
            Some(Difficulty::Easy)
        );
    }

    #[test]
    fn naming_a_new_singer() {
        let mut r = records();
        let mut s = screen(&[0, 1], false, &r);
        s.focus = Focus::Card(1, Spot::Next);
        press(&mut s, Action::Random, &mut r);
        assert!(s.dialog.is_some());
        // "Jo" is taken: typed on a real keyboard, Enter finishes.
        s.update(&[], "jo", true, &mut r, &Writer::none());
        s.update(
            &[Press {
                action: Action::Confirm,
                repeat: false,
            }],
            "",
            true,
            &mut r,
            &Writer::none(),
        );
        assert_eq!(
            s.dialog.as_ref().and_then(|d| d.problem),
            Some(NameProblem::Taken)
        );
        // With the controller: B deletes, then L, E, N... on the keys.
        press(&mut s, Action::Back, &mut r);
        press(&mut s, Action::Back, &mut r);
        for key in ["L", "E", "N", "A"] {
            let at = name_keys()
                .iter()
                .position(|(k, ..)| *k == Key::Letter(key.chars().next().unwrap_or('A')))
                .unwrap_or(0);
            if let Some(d) = &mut s.dialog {
                d.key = at;
            }
            press(&mut s, Action::Confirm, &mut r);
        }
        assert_eq!(s.dialog.as_ref().map(|d| d.name.as_str()), Some("Lena"));
        press(&mut s, Action::Pause, &mut r);
        assert!(s.dialog.is_none());
        let lena = r.profiles.iter().find(|p| p.name == "Lena").map(|p| p.id);
        assert_eq!(lena, Some(3));
        assert_eq!(s.card(1).map(|c| c.seat), Some(Seat::Profile(3)));
        // Moving on the keys: right from J wraps to nothing, down to T.
        press(&mut s, Action::Random, &mut r);
        if let Some(d) = &mut s.dialog {
            d.key = 9;
        }
        press(&mut s, Action::Down, &mut r);
        assert_eq!(s.dialog.as_ref().map(|d| d.key), Some(19));
        // B on an empty name closes it.
        press(&mut s, Action::Back, &mut r);
        assert!(s.dialog.is_none());
    }

    #[test]
    fn start_and_back() {
        let mut r = records();
        let mut s = screen(&[0], false, &r);
        assert_eq!(press(&mut s, Action::Pause, &mut r), PlayersNext::Start);
        assert_eq!(press(&mut s, Action::Back, &mut r), PlayersNext::Back);
        let lineup = s.into_lineup(&mut r, &Writer::none());
        assert_eq!(lineup.seats, [Some(Seat::Profile(2)), None, None, None]);
        assert_eq!(r.lineup, lineup.seats);
    }
}
