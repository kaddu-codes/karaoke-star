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
use crate::crown::Crown;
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
use crate::store::records::{Records, Seat};
use crate::store::writer::{Write, Writer};
use crate::strings;
use crate::theme::{Rgba, Theme};
use crate::ui::hints::HintBar;
use crate::ui::key_caps::KeyCaps;
use crate::ui::motion::{self, Appear};
use crate::ui::name_dialog::{DialogEvent, NameDialog};
use crate::ui::neon;
use crate::ui::text_cache::TextCache;
use crate::ui::widgets::{self, ButtonKind};
use crate::ui::{Rect, focus};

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
    /// Who sings: ←→ go through the profiles.
    Name,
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
/// Cards come in one after another, this far apart.
const CARD_STAGGER_S: f32 = 0.06;

#[derive(Debug, Clone, PartialEq)]
struct Card {
    slot: usize,
    seat: Seat,
    /// The duet part chosen with "Sings"; `None` until then: the default.
    part: Option<usize>,
    /// A guest's difficulty on this card.
    guest_difficulty: Difficulty,
    level: f32,
    /// The card coming in, after the ones before it.
    appear: Appear,
}

/// The name dialog for a new singer on card `slot`.
struct Dialog {
    slot: usize,
    keys: NameDialog,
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
    /// The buttons shown on Back to songs and Start.
    caps: KeyCaps,
    crown: Crown,
    /// The parts' singers from the file, by part.
    part_names: Vec<Option<String>>,
    heard: Vec<Heard>,
    /// The last frame's size in design units.
    size: (f32, f32),
    /// The preview's beat, 1 on it falling to 0.
    beat: f32,
}

impl PlayersScreen {
    /// `mics` with their slots: kept from the last song, or new.
    /// Who wears the crown from the last song.
    pub fn set_crown(&mut self, crown: Crown) {
        self.crown = crown;
    }

    /// How hard the preview's beat hits now, 1 to 0: Start swells with it.
    pub fn set_beat(&mut self, beat: f32) {
        self.beat = beat;
    }

    /// The duet's parts by the singers the file names (`#P1`, `#P2`).
    pub fn set_part_names(&mut self, names: Vec<Option<String>>) {
        self.part_names = names;
    }

    /// "Elton John", or "Part 1" when the file names nobody.
    fn part_name(&self, part: usize) -> String {
        match self.part_names.get(part) {
            Some(Some(name)) if !name.trim().is_empty() => name.trim().to_owned(),
            _ => strings::part(part as u8 + 1),
        }
    }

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
                (Glyph::LeftRight, strings::HINT_CHANGE),
                (Glyph::Action(Action::Confirm), strings::HINT_NEXT),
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
            caps: KeyCaps::new(&[Glyph::Action(Action::Back), Glyph::Action(Action::Pause)]),
            crown: Crown::default(),
            part_names: Vec::new(),
            heard: Vec::new(),
            size: (1280.0, 720.0),
            beat: 0.0,
        };
        for &slot in slots.iter().take(4) {
            screen.add_card(slot, records, guest);
        }
        if let Some(first) = screen.cards.first() {
            screen.focus = Focus::Card(first.slot, Spot::Name);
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
            appear: Appear::after(CARD_STAGGER_S * slot as f32),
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
        if let Some(dialog) = &mut self.dialog {
            dialog.keys.typed(typed);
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
                Focus::Card(slot, Spot::Name)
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
                        keys: NameDialog::new(
                            strings::tr(strings::NEW_SINGER),
                            strings::tr(strings::NAME_HELP),
                            "",
                        ),
                    });
                }
            }
            Action::PreviousTab | Action::NextTab => {
                let forward = press.action == Action::NextTab;
                let spot = match self.focus {
                    Focus::Card(_, spot) => spot,
                    _ => Spot::Name,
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
                        Focus::Card(slot, Spot::Name)
                    };
                }
            }
            Action::Confirm => match self.focus {
                Focus::Back => return PlayersNext::Back,
                Focus::Start => return PlayersNext::Start,
                Focus::Card(slot, spot) => self.focus = self.after(slot, spot),
            },
            // On a card, ←→ change the row's value.
            Action::Left | Action::Right if matches!(self.focus, Focus::Card(..)) => {
                let by = if press.action == Action::Right { 1 } else { -1 };
                match self.focus {
                    Focus::Card(slot, Spot::Name) => self.turn(slot, by, records),
                    Focus::Card(slot, Spot::Part) => {
                        let part = 1 - self.part_of(slot).min(1);
                        if let Some(card) = self.cards.iter_mut().find(|c| c.slot == slot) {
                            card.part = Some(part);
                        }
                    }
                    Focus::Card(slot, Spot::Level) => self.step_level(slot, by, records, writer),
                    _ => {}
                }
            }
            action => {
                if let Some(direction) = action.direction() {
                    self.move_focus(direction);
                }
            }
        }
        PlayersNext::Stay
    }

    /// Where A goes from a card's row: its next row, then the next card's
    /// name, and after the last card Start.
    fn after(&self, slot: usize, spot: Spot) -> Focus {
        let targets = self.targets();
        let rows: Vec<Spot> = targets
            .iter()
            .filter_map(|(f, _)| match f {
                Focus::Card(s, spot) if *s == slot => Some(*spot),
                _ => None,
            })
            .collect();
        if let Some(at) = rows.iter().position(|r| *r == spot)
            && let Some(next) = rows.get(at + 1)
        {
            return Focus::Card(slot, *next);
        }
        self.cards
            .iter()
            .map(|c| c.slot)
            .find(|&s| s > slot)
            .map_or(Focus::Start, |s| Focus::Card(s, Spot::Name))
    }

    /// One difficulty easier (`by` -1) or harder (+1), stopping at Easy and
    /// Hard. A profile keeps it.
    fn step_level(&mut self, slot: usize, by: isize, records: &mut Records, writer: &Writer) {
        let Some(card) = self.cards.iter_mut().find(|c| c.slot == slot) else {
            return;
        };
        let next = |d: Difficulty| match (d, by > 0) {
            (Difficulty::Easy, true) | (Difficulty::Hard, false) => Difficulty::Medium,
            (Difficulty::Medium, true) | (Difficulty::Hard, true) => Difficulty::Hard,
            (Difficulty::Medium, false) | (Difficulty::Easy, false) => Difficulty::Easy,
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

    fn on_dialog(
        &mut self,
        action: Action,
        from_keyboard: bool,
        records: &mut Records,
        writer: &Writer,
    ) {
        let area = self.dialog_area();
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        match dialog.keys.handle(action, from_keyboard, &self.theme, area) {
            DialogEvent::Stay => {}
            DialogEvent::Cancel => self.dialog = None,
            DialogEvent::Done(name) => self.finish(&name, records, writer),
        }
    }

    /// Makes the profile and puts it on the card, unless the name won't do.
    fn finish(&mut self, name: &str, records: &mut Records, writer: &Writer) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        if let Some(problem) = records.name_problem(name) {
            dialog.keys.set_problem(problem);
            return;
        }
        let profile = records.new_profile(name, avatars::COUNT);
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
                Seat::Guest => strings::tr(strings::GUEST).to_owned(),
                Seat::Profile(id) => records.profile(id).map_or_else(
                    || strings::tr(strings::GUEST).to_owned(),
                    |p| p.name.clone(),
                ),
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

    /// A pointer at `at` (SPEC section 11, Pointing): what is under it
    /// takes focus. Returns what a click there presses: on a card's row,
    /// its left or right end steps it.
    pub fn point(&mut self, at: (f32, f32)) -> Vec<Action> {
        let area = self.dialog_area();
        if let Some(dialog) = &mut self.dialog {
            return dialog.keys.point(at, &self.theme, area);
        }
        let targets = self.targets();
        let Some(focus) = crate::ui::hit(&targets, at) else {
            return Vec::new();
        };
        self.focus = focus;
        match focus {
            Focus::Back | Focus::Start => vec![Action::Confirm],
            Focus::Card(..) => {
                let rect = targets
                    .iter()
                    .find(|(f, _)| *f == focus)
                    .map_or(Rect::default(), |(_, r)| *r);
                let third = rect.w / 3.0;
                if at.0 < rect.x + third {
                    vec![Action::Left]
                } else if at.0 > rect.x + rect.w - third {
                    vec![Action::Right]
                } else {
                    Vec::new()
                }
            }
        }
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
                Focus::Card(card.slot, Spot::Name),
                Rect::new(inner, name_y, inner_w, l.arrow_size),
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

    /// The name dialog is centred above the footer.
    fn dialog_area(&self) -> (f32, f32) {
        (self.size.0, self.size.1 - self.theme.lineup.footer_height)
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
        neon::ground(list, &self.theme);
        let mut uploads = Vec::new();
        self.draw_header(list, text, covers, &mut uploads);
        for slot in 0..4 {
            match self.card(slot).cloned() {
                Some(card) => self.draw_card(list, text, covers, &mut uploads, &card, records),
                None => self.draw_empty(list, text, slot),
            }
        }
        self.draw_footer(list, text, symbols);
        let area = self.dialog_area();
        if let Some(dialog) = &mut self.dialog {
            dialog.keys.draw(list, text, &self.theme, symbols, area);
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
            strings::tr(strings::WHO_SINGS),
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
            format!(
                "{}, {}",
                self.song.artist,
                strings::tr(strings::DUET).to_lowercase()
            )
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
        let mark = list.mark();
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
                .map_or(Picture::Guest, |p| Picture::of(&p.avatar)),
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
        // The last winner keeps the crown (SPEC section 8).
        if self.crown.wears(card.slot, card.seat) {
            let r = &theme.results;
            list.crown(
                (ax + l.crown_x, ay + l.crown_y),
                l.crown_width,
                l.crown_turn.to_radians(),
                (r.crown, r.crown_band),
                (r.crown_glow, r.crown_glow_color),
            );
        }

        // The name between its arrows, and the note under it.
        let inner = r.x + l.head_padding;
        let inner_w = r.w - 2.0 * l.head_padding;
        // Focused, both arrows get the ring: ←→ work them.
        let name_focused = focus == Focus::Card(card.slot, Spot::Name);
        for (right, x) in [(false, inner), (true, inner + inner_w - l.arrow_size)] {
            let rect = Rect::new(x, name_y, l.arrow_size, l.arrow_size);
            if name_focused {
                widgets::focus_ring(list, theme, rect, l.arrow_radius, 1.0);
            }
            list.rect(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                &Shape::rounded(l.fill, l.arrow_radius),
            );
            draw_chevron(list, rect, right, l.arrow_line, ui.text);
        }
        let name = match card.seat {
            Seat::Profile(id) => records
                .profile(id)
                .map_or(strings::tr(strings::GUEST), |p| p.name.as_str()),
            Seat::Guest => strings::tr(strings::GUEST),
            Seat::Out => strings::tr(strings::SITTING_OUT),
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
                || strings::tr(strings::FIRST_TIME).to_owned(),
                |p| strings::best_here(p.score),
            ),
            Seat::Guest => strings::tr(strings::SCORE_NOT_SAVED).to_owned(),
            Seat::Out => strings::tr(strings::MIC_IGNORED).to_owned(),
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
                rows.push((
                    Spot::Part,
                    strings::tr(strings::SINGS),
                    self.part_name(part),
                ));
            }
            rows.push((
                Spot::Level,
                strings::tr(strings::DIFFICULTY),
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
                // A long part name ("Elton John") is cut to fit beside it.
                let room = rect.w - 3.0 * l.row_padding - block.width;
                let block = self.cache.fitted(
                    text,
                    &value,
                    TextStyle::new(l.row_size, l.row_value_weight),
                    room,
                );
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
        motion::come_in(list, mark, &card.appear, &self.theme);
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
            strings::tr(strings::PLUG_IN_MIC),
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
        neon::bar_line(list, theme, (0.0, top, list.width, theme.widgets.bar_line));
        let (back, start) = self.footer_buttons();
        let dialog_open = self.dialog.is_some();
        self.caps.prepare(text, theme, symbols);
        let back_cap = self.caps.get(Glyph::Action(Action::Back));
        let start_cap = self.caps.get(Glyph::Action(Action::Pause));
        let label = self.cache.get(
            text,
            strings::tr(strings::BACK_TO_SONGS),
            TextStyle::new(l.back_size, l.back_weight),
        );
        let back_w = label.width + 2.0 * l.back_padding + widgets::key_room(theme, back_cap);
        let back = Rect::new(back.x, back.y, back_w, back.h);
        widgets::keyed_button(
            list,
            text,
            theme,
            back,
            (label, back_cap),
            ButtonKind::Secondary,
            !dialog_open && self.focus == Focus::Back,
            1.0,
        );
        let label = self.cache.get(
            text,
            strings::tr(strings::START),
            TextStyle::new(l.start_size, l.start_weight),
        );
        let w = label.width + 2.0 * l.start_padding + widgets::key_room(theme, start_cap);
        let start = Rect::new(start.x + start.w - w, start.y, w, start.h);
        // Start swells on the preview's beat.
        let grow = l.start_beat_grow * self.beat;
        let (gw, gh) = (start.w * grow, start.h * grow);
        let start_drawn = Rect::new(
            start.x - gw / 2.0,
            start.y - gh / 2.0,
            start.w + gw,
            start.h + gh,
        );
        widgets::keyed_button(
            list,
            text,
            theme,
            start_drawn,
            (label, start_cap),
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
}

fn difficulty_name(difficulty: Difficulty) -> &'static str {
    match difficulty {
        Difficulty::Easy => strings::tr(strings::DIFFICULTY_EASY),
        Difficulty::Medium => strings::tr(strings::DIFFICULTY_MEDIUM),
        Difficulty::Hard => strings::tr(strings::DIFFICULTY_HARD),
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
    use crate::store::records::NameProblem;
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
        s.focus = Focus::Card(1, Spot::Name);
        press(&mut s, Action::Right, &mut r);
        assert_eq!(s.card(1).map(|c| c.seat), Some(Seat::Out));
        press(&mut s, Action::Right, &mut r);
        assert_eq!(s.card(1).map(|c| c.seat), Some(Seat::Profile(1)));
        press(&mut s, Action::Right, &mut r);
        assert_eq!(s.card(1).map(|c| c.seat), Some(Seat::Guest));
        press(&mut s, Action::Left, &mut r);
        assert_eq!(s.card(1).map(|c| c.seat), Some(Seat::Profile(1)));
        // ←→ never leave the card.
        assert_eq!(s.focus, Focus::Card(1, Spot::Name));
    }

    #[test]
    fn parts_default_and_flip() {
        let mut r = records();
        let mut s = screen(&[0, 1, 3], true, &r);
        // Slot 2 isn't connected; three singers: P1 part 1, P2 part 1, P4
        // part 2.
        assert_eq!([s.part_of(0), s.part_of(1), s.part_of(3)], [0, 0, 1]);
        s.focus = Focus::Card(1, Spot::Part);
        press(&mut s, Action::Right, &mut r);
        assert_eq!(s.part_of(1), 1);
        // Down from the name goes to "Sings", then "Difficulty".
        s.focus = Focus::Card(0, Spot::Name);
        press(&mut s, Action::Down, &mut r);
        assert_eq!(s.focus, Focus::Card(0, Spot::Part));
        press(&mut s, Action::Down, &mut r);
        assert_eq!(s.focus, Focus::Card(0, Spot::Level));
        // RB: the same row on the next card.
        press(&mut s, Action::NextTab, &mut r);
        assert_eq!(s.focus, Focus::Card(1, Spot::Level));
    }

    #[test]
    fn a_goes_row_by_row_then_to_the_next_player_then_start() {
        let mut r = records();
        // Card 2 sits out: it has only its name row.
        let mut s = screen(&[0, 2, 3], true, &r);
        assert_eq!(s.focus, Focus::Card(0, Spot::Name));
        let mut seen = Vec::new();
        for _ in 0..6 {
            press(&mut s, Action::Confirm, &mut r);
            seen.push(s.focus);
        }
        assert_eq!(
            seen,
            [
                Focus::Card(0, Spot::Part),
                Focus::Card(0, Spot::Level),
                Focus::Card(2, Spot::Name),
                Focus::Card(3, Spot::Name),
                Focus::Card(3, Spot::Part),
                Focus::Card(3, Spot::Level),
            ]
        );
        press(&mut s, Action::Confirm, &mut r);
        assert_eq!(s.focus, Focus::Start);
        assert_eq!(press(&mut s, Action::Confirm, &mut r), PlayersNext::Start);
    }

    #[test]
    fn parts_are_named_after_their_singers() {
        let r = records();
        let mut s = screen(&[0, 1], true, &r);
        assert_eq!(s.part_name(0), "Part 1");
        s.set_part_names(vec![Some("Elton John".to_owned()), Some(" ".to_owned())]);
        assert_eq!(s.part_name(0), "Elton John");
        assert_eq!(s.part_name(1), "Part 2");
    }

    #[test]
    fn a_profile_keeps_its_difficulty() {
        let mut r = records();
        let mut s = screen(&[0, 1], false, &r);
        s.focus = Focus::Card(0, Spot::Level);
        press(&mut s, Action::Right, &mut r);
        press(&mut s, Action::Right, &mut r);
        assert_eq!(r.profile(2).map(|p| p.difficulty), Some(Difficulty::Hard));
        s.focus = Focus::Card(1, Spot::Level);
        press(&mut s, Action::Left, &mut r);
        press(&mut s, Action::Left, &mut r);
        assert_eq!(
            s.card(1).map(|c| c.guest_difficulty),
            Some(Difficulty::Easy)
        );
    }

    #[test]
    fn naming_a_new_singer() {
        let mut r = records();
        let mut s = screen(&[0, 1], false, &r);
        s.focus = Focus::Card(1, Spot::Name);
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
            s.dialog.as_ref().and_then(|d| d.keys.problem()),
            Some(NameProblem::Taken)
        );
        // With the controller: B deletes, then L, E, N, A on the keys.
        press(&mut s, Action::Back, &mut r);
        press(&mut s, Action::Back, &mut r);
        let area = s.dialog_area();
        let typing = s
            .dialog
            .as_ref()
            .map(|d| crate::ui::name_dialog::presses_for(&d.keys, "lena", &s.theme, area))
            .unwrap_or_default();
        for action in typing {
            press(&mut s, action, &mut r);
        }
        assert_eq!(
            s.dialog.as_ref().map(|d| d.keys.name.as_str()),
            Some("Lena")
        );
        press(&mut s, Action::Pause, &mut r);
        assert!(s.dialog.is_none());
        let lena = r.profiles.iter().find(|p| p.name == "Lena").map(|p| p.id);
        assert_eq!(lena, Some(3));
        assert_eq!(s.card(1).map(|c| c.seat), Some(Seat::Profile(3)));
        // B on an empty name closes it.
        press(&mut s, Action::Random, &mut r);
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
