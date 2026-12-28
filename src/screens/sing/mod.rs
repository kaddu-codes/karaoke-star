//! The singing screen: notes, lyrics, background, and for each microphone
//! a marker, sung blocks and a live score. SPEC section 8, "Singing", and
//! design `05-singing-clean`.
//!
//! Everything that moves takes its time from the audio clock (rule 1): the
//! screen reads `Playback::position_s` once per frame and derives note
//! positions, the pitch view, lyric highlights and the progress bar from it.
//! Frame time is only used for the 3-2-1 countdown, which runs while the
//! music is paused, for how long a notice stays up, and to move sparkles,
//! which are decoration and stop while paused.
//!
//! The video's position is derived from the same clock, see
//! `timing::video_time`. So is what the mics heard: each result carries the
//! moment it was sung, which `mic_clock::song_time_of` turns into song time.

pub mod background;
pub mod pause;
pub mod singers;
pub mod view;

use crate::audio::mic::{Heard, Mic};
use crate::audio::mic_clock::song_time_of;
use crate::audio::{Playback, Role};
use crate::gpu::backdrop::Backdrop;
use crate::gpu::draw::{DrawList, MarkerShape, Shape};
use crate::gpu::text::{Text, TextBlock, TextStyle};
use crate::input::glyphs::{Glyph, Symbols};
use crate::input::{Action, Press};
use crate::library::thumbs::Picture;
use crate::media::picture;
use crate::palette::Palette;
use crate::scoring::highlights::{self, Highlight};
use crate::scoring::{Difficulty, Outcome, Score, Sheet};
use crate::screens::covers::Covers;
use crate::screens::sparkles::Sparkles;
use crate::song::lyrics::{self, Phrase};
use crate::song::timing::{Skip, SkipTo, last_note_end_s, skip_at, video_time};
use crate::song::{NoteKind, Song};
use crate::sound::{self, Cue};
use crate::store::settings::{SparkleLevel, volume};
use crate::strings;
use crate::theme::{Rgba, Theme};
use crate::ui::Rect;
use crate::ui::key_caps::KeyCaps;
use crate::ui::neon;
use crate::ui::records::{self, Spin};
use crate::ui::text_cache::TextCache;
use crate::ui::widgets::{self, ButtonKind};
use crate::visualiser::Visualiser;
use background::{Background, BackgroundFiles, Mode};
use pause::{Choice, MenuOptions, Outcome as MenuOutcome, PauseMenu, Values};
use singers::{Sung, SungBlock, lanes};
use std::collections::BTreeMap;
use std::sync::mpsc::Receiver;
use tracing::warn;

/// Someone about to sing: from the players screen, or the `sing` command.
pub struct SingerSetup {
    /// 0 for P1.
    pub slot: usize,
    pub mic: Mic,
    pub name: String,
    pub difficulty: Difficulty,
    /// The duet part: 0 for part 1. Ignored for other songs.
    pub part: usize,
}
use view::{PitchView, ScrollSpeed, TimedVoice, note_area_visibility};

/// SPEC section 5, "Resume after pause": count down this long, then play
/// on from where the song was paused.
const COUNTDOWN_S: f64 = 3.0;
/// SPEC section 8: the "now" line is at 25% of the width.
const NOW_LINE_AT: f32 = 0.25;
/// How long a notice (a missing codec, a background change) stays up.
const NOTICE_S: f64 = 5.0;
/// The position moved this much more or less than the time that passed:
/// a seek or rewind, so the trails start over.
const JUMP_S: f64 = 0.25;
/// How far the newest pitch lags behind the song, at least and at most.
/// Pitch arrives in bursts; the marker is drawn this far back so it moves
/// evenly instead of jumping with each burst.
const MIN_LAG_S: f64 = 0.03;
const MAX_LAG_S: f64 = 0.25;
/// Where the lag starts: about what a PipeWire system shows.
const START_LAG_S: f64 = 0.1;
/// Each frame the lag eases this share of the way down to what is seen:
/// it rises at once with a late burst and falls over a second or two.
const LAG_EASE: f64 = 0.01;
/// The newest block counts as "being sung" if it ends this close to the tip.
const GOLD_STREAM_GAP_S: f64 = 0.05;
/// A golden note gets its burst if it ended at most this long ago.
const BURST_WITHIN_S: f64 = 0.3;
/// Sparkles drift left at this share of the notes' speed (the design's).
const SPARK_DRIFT: f64 = 0.45;
/// "Hit as a whole": this share of the note's steps.
const WHOLE_NOTE: f64 = 0.9;
/// The skip button fades in and out over this long, in song seconds.
const SKIP_FADE_S: f64 = 0.3;

/// What the screen wants after an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    /// Left during the song: nothing to show or save (SPEC section 10).
    Quit,
    /// The song is over: show the results.
    Results,
    /// From the pause menu: the same singers from the start.
    Restart,
    /// From the pause menu: back to the players screen.
    ChangePlayers,
}

/// What the settings decide for a song (SPEC section 8). The pause menu
/// changes some of them mid-song; `SingScreen::take_changes` hands them
/// back to be saved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SingSettings {
    pub background: Mode,
    /// Percent.
    pub dimming: u8,
    pub sparkles: SparkleLevel,
    /// The visualiser takes its colours from the song's cover.
    pub cover_colors: bool,
    pub large: bool,
    pub syllables: bool,
    pub scoring: bool,
    pub speed: ScrollSpeed,
    /// Percent.
    pub music: u8,
    pub original_singer: u8,
    /// This song's lyric timing: positive shows notes and lyrics later.
    pub lyric_offset_ms: i32,
    /// The pause menu offers "Change players" (not for `sing`).
    pub can_change_players: bool,
    /// SPEC section 6: how late a mic hears, in seconds, for mics without
    /// their own (`SingScreen::set_mic_delays`).
    pub mic_delay_s: f64,
}

impl Default for SingSettings {
    fn default() -> Self {
        SingSettings {
            background: Mode::Video,
            dimming: 50,
            sparkles: SparkleLevel::Full,
            cover_colors: true,
            large: false,
            syllables: false,
            scoring: true,
            speed: ScrollSpeed::Normal,
            music: 100,
            original_singer: 100,
            lyric_offset_ms: 0,
            can_change_players: false,
            mic_delay_s: 0.120,
        }
    }
}

/// One singer's performance, for the results screen.
#[derive(Debug, Clone)]
pub struct PlayerResult {
    /// 0 for P1.
    pub slot: usize,
    /// The voice sung: 0 for part 1.
    pub voice: usize,
    pub difficulty: Difficulty,
    pub outcome: Outcome,
    /// Every highlight earned, and the one picked (`pick_highlights`).
    pub earned: Vec<Highlight>,
    pub highlight: Option<Highlight>,
}

/// Everyone's results, and the teams for a duet with four singers.
#[derive(Debug, Clone)]
pub struct Results {
    pub players: Vec<PlayerResult>,
    /// For each player, team 0 (P1 and P2's part) or 1. `None` when everyone
    /// plays for themselves.
    pub teams: Option<Vec<usize>>,
}

impl Results {
    /// One highlight each (SPEC section 7). `improved[i]`: player `i`'s
    /// points up on their last time, for "most improved".
    pub fn pick_highlights(&mut self, improved: &[Option<u32>]) {
        let mut earned: Vec<Vec<Highlight>> =
            self.players.iter().map(|p| p.earned.clone()).collect();
        highlights::most_improved(&mut earned, improved);
        let scores: Vec<u32> = self.players.iter().map(|p| p.outcome.total).collect();
        for (player, pick) in self
            .players
            .iter_mut()
            .zip(highlights::assign(&earned, &scores))
        {
            player.highlight = pick;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Playing,
    Paused,
    /// Counting down to resume, still paused; seconds left.
    Countdown(f64),
}

struct Lane {
    voice: usize,
    /// Indices into `SingScreen::singers`.
    singers: Vec<usize>,
    notes: TimedVoice,
    view: PitchView,
    /// Note bars' height and corner radius in this lane: the theme's,
    /// smaller when the song's range needs it.
    bar: f32,
    bar_radius: f32,
    color: Rgba,
    label: Option<TextBlock>,
}

/// A player with a microphone.
struct Singer {
    /// 0 for P1: decides colour and marker shape (rule 8).
    slot: usize,
    mic: Mic,
    name: TextBlock,
    /// The duet part chosen.
    part: usize,
    sung: Sung,
    difficulty: Difficulty,
    /// The voice this singer is scored against, and the score.
    voice: usize,
    score: Score,
    /// The score shown and its text, laid out again when it changes.
    shown: Option<(u32, TextBlock)>,
    /// Perfect lines so far, to notice a new one.
    perfect_lines: u32,
    /// Won the last song: wears the crown before the name.
    crowned: bool,
    /// How far behind the song (after the mic delay) the newest pitch
    /// usually is. Starts high and settles.
    lag_s: f64,
    /// How late this singer's mic hears (SPEC section 6).
    delay_s: f64,
}

/// "Perfect!" over a lane, from this song position on.
struct Pop {
    lane: usize,
    at_s: f64,
}

/// How long "Perfect!" shows, in song seconds.
const POP_S: f64 = 1.1;

/// The lane of `voice`.
fn index_of_lane(lanes: &[Lane], voice: usize) -> usize {
    lanes.iter().position(|l| l.voice == voice).unwrap_or(0)
}

/// "Perfect!" after a perfect line: it pops up over the lane, rises a
/// little and fades, timed by the song (rule 1).
fn draw_pops(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    (perfect, pops): (&TextBlock, &mut Vec<Pop>),
    now_s: f64,
    (lane_h, top): (f32, f32),
) {
    pops.retain(|p| (0.0..POP_S).contains(&(now_s - p.at_s)));
    let sing = &theme.sing;
    let gold = theme.notes.gold;
    for pop in pops.iter() {
        let age = ((now_s - pop.at_s) / POP_S).clamp(0.0, 1.0) as f32;
        let alpha = 1.0 - age * age;
        let lane_top = sing.lane_top + top + pop.lane as f32 * (lane_h + sing.lane_gap);
        let rise = age * sing.perfect_size * 0.4;
        let y = lane_top + (lane_h - perfect.height) / 2.0 - rise;
        let x = sing.perfect_x;
        if let Some(shadow) = sing.shadow.0 {
            let offset = sing.shadow_offset;
            text.draw(list, perfect, x, y + offset, |_| shadow.faded(alpha));
        }
        text.draw(list, perfect, x, y, |_| gold.faded(alpha));
    }
}

/// How many of the visualiser's sparks the "Sparkles" setting leaves.
fn spark_share(level: SparkleLevel) -> f32 {
    match level {
        SparkleLevel::Full => 1.0,
        SparkleLevel::Subtle => 1.0 / 3.0,
        SparkleLevel::Off => 0.0,
    }
}

/// A short message at the top right.
struct Notice {
    text: String,
    block: Option<TextBlock>,
    left_s: f64,
}

/// A shaped lyric line, remembered while it is on screen.
struct ShapedLine {
    phrase: usize,
    max_width: f32,
    block: TextBlock,
}

pub struct SingScreen {
    theme: Theme,
    playback: Playback,
    song: Song,
    phrases: Vec<Phrase>,
    lanes: Vec<Lane>,
    /// What counts for scoring, one per voice.
    sheets: Vec<Sheet>,
    /// Difficulty by slot, for singers who join later too.
    difficulties: [Difficulty; 4],
    sparkles: Sparkles,
    /// The record by the title (themes with `[records]`): the song's cover
    /// on its label, turning while the song plays.
    cover: Option<std::path::PathBuf>,
    spin: Spin,
    /// The menu's values when it opened: changed ones are saved.
    values_when_paused: Values,
    /// Golden notes already given their burst, per singer slot.
    burst: [Option<usize>; 4],
    /// Someone hit a golden note in the last frame drawn.
    golden_hit: bool,
    start_s: f64,
    settings: SingSettings,
    /// Mics' own delays in ms, by name.
    mic_delays: BTreeMap<String, u16>,
    /// The pause menu changed something not yet handed back.
    changed: bool,
    menu: Option<PauseMenu>,
    /// The song has a `#VOCALS` track.
    has_vocals: bool,
    state: State,
    position_s: f64,
    /// Syllables on the note bars.
    syllables: TextCache,
    /// "Skip intro" and "Skip outro", and the button that does it.
    skip_labels: TextCache,
    skip_caps: KeyCaps,
    background: Background,
    visualiser: Visualiser,
    /// The cover's colours for it, until they are found.
    cover_colors: Option<Receiver<anyhow::Result<Option<Palette>>>>,
    /// This frame's video frame, picture or visualiser, chosen in `update`.
    backdrop: Option<Backdrop>,
    notice: Option<Notice>,
    singers: Vec<Singer>,
    heard: Vec<Heard>,
    /// When the position last jumped, on the playback timer. Anything sung
    /// before it belongs to the old position.
    jumped_at_s: f64,
    /// Reused each frame for the blocks being drawn.
    blocks: Vec<SungBlock>,

    title: TextBlock,
    paused: TextBlock,
    countdown: [TextBlock; 3],
    perfect: TextBlock,
    /// "Perfect!" showing over lanes.
    pops: Vec<Pop>,
    /// Who sings: one per voice, then "Together".
    who: Vec<TextBlock>,
    current: Option<ShapedLine>,
    next: Option<ShapedLine>,
}

impl SingScreen {
    pub fn new(
        theme: Theme,
        song: Song,
        playback: Playback,
        files: BackgroundFiles,
        // Who sings, and the difficulty by slot for those who join later.
        (setups, difficulties): (Vec<SingerSetup>, [Difficulty; 4]),
        settings: SingSettings,
        text: &mut Text,
    ) -> SingScreen {
        let theme = if settings.large {
            theme.with_large_text()
        } else {
            theme
        };
        playback.set_volume(Role::Music, volume(settings.music));
        playback.set_volume(Role::Vocals, volume(settings.original_singer));
        let has_vocals = playback.has_vocals();
        let sing = &theme.sing;
        let start_s = song.start_s.unwrap_or(0.0);
        let mut sheets: Vec<Sheet> = song.voices.iter().map(|v| Sheet::new(&song, v)).collect();
        // A song always has a voice, but an empty sheet keeps indexing safe.
        if sheets.is_empty() {
            sheets.push(Sheet::default());
        }
        let name_style = TextStyle::new(sing.label_size, sing.label_weight);
        let mut singers: Vec<Singer> = setups
            .into_iter()
            .take(4)
            .map(|setup| {
                let name = text.layout(&setup.name, name_style);
                let delay_s = settings.mic_delay_s;
                new_singer(setup, name, &sheets, delay_s)
            })
            .collect();
        singers.sort_by_key(|s| s.slot);
        let parts: Vec<usize> = singers.iter().map(|s| s.part).collect();
        let lanes = build_lanes(&theme, &song, &parts, text);
        assign_voices(&mut singers, &lanes, &sheets);

        let who_style = TextStyle::new(sing.who_size, sing.who_weight);
        let mut who: Vec<TextBlock> = (0..song.voices.len())
            .map(|i| text.layout(&voice_name(&song, i), who_style))
            .collect();
        who.push(text.layout(strings::tr(strings::TOGETHER), who_style));

        let big = TextStyle::new(sing.countdown_size, theme.lyrics.weight);
        let title = text.layout(
            &song.title,
            TextStyle::new(sing.title_size, sing.title_weight),
        );
        let paused = text.layout(
            strings::tr(strings::PAUSED),
            TextStyle::new(theme.lyrics.size, theme.lyrics.weight),
        );
        let countdown = [
            text.layout("1", big),
            text.layout("2", big),
            text.layout("3", big),
        ];
        let perfect = text.layout(
            strings::tr(strings::PERFECT),
            TextStyle::new(sing.perfect_size.max(1.0), theme.lyrics.weight),
        );

        let cover = files.cover.clone();
        // Video falls back by itself when the song has none.
        let background = Background::new(
            files,
            settings.background,
            settings.sparkles != SparkleLevel::Off,
            sing.cover_blur,
            video_time(&song, start_s),
        );

        let mut sparkles = Sparkles::default();
        sparkles.set_level(settings.sparkles);
        let mut visualiser = Visualiser::new(theme.visualiser.clone(), &song.title);
        visualiser.set_sparks(spark_share(settings.sparkles));
        let cover_colors = cover
            .clone()
            .filter(|_| settings.cover_colors)
            .map(picture::colors_in_background);
        SingScreen {
            background,
            visualiser,
            cover_colors,
            backdrop: None,
            notice: None,
            singers,
            sheets,
            difficulties,
            sparkles,
            cover,
            spin: Spin::default(),
            values_when_paused: Values {
                background: settings.background,
                dimming: settings.dimming,
                sparkles: settings.sparkles,
                original_singer: settings.original_singer,
                lyric_offset_ms: settings.lyric_offset_ms,
            },
            burst: [None; 4],
            golden_hit: false,
            blocks: Vec::new(),
            heard: Vec::new(),
            jumped_at_s: 0.0,
            phrases: lyrics::phrases(&song),
            lanes,
            start_s,
            settings,
            mic_delays: BTreeMap::new(),
            changed: false,
            menu: None,
            has_vocals,
            state: State::Playing,
            // Below the start during the lead-in (`timing::lead_in_s`).
            position_s: start_s - playback.lead_s(),
            syllables: TextCache::default(),
            skip_labels: TextCache::default(),
            skip_caps: KeyCaps::new(&[Glyph::Action(Action::Confirm)]),
            title,
            paused,
            countdown,
            perfect,
            pops: Vec::new(),
            who,
            current: None,
            next: None,
            song,
            playback,
            theme,
        }
    }

    /// Each mic's own delay in ms, by name (Settings › Microphones);
    /// mics not in it use `SingSettings::mic_delay_s`.
    pub fn set_mic_delays(&mut self, delays: &BTreeMap<String, u16>) {
        self.mic_delays = delays.clone();
        for i in 0..self.singers.len() {
            let delay_s = self.delay_of(&self.singers[i].mic.info.name);
            self.singers[i].delay_s = delay_s;
        }
    }

    fn delay_of(&self, mic: &str) -> f64 {
        self.mic_delays
            .get(mic)
            .map_or(self.settings.mic_delay_s, |ms| f64::from(*ms) / 1000.0)
    }

    /// The singers in these slots won the last song and wear the crown.
    pub fn set_crowned(&mut self, slots: &[usize]) {
        for singer in &mut self.singers {
            singer.crowned = slots.contains(&singer.slot);
        }
    }

    /// True while something on screen moves, so every frame must be drawn.
    /// Someone is hitting a golden note right now.
    pub fn golden_hit(&self) -> bool {
        self.golden_hit
    }

    pub fn is_animating(&self) -> bool {
        let moving = match self.state {
            State::Playing => !self.playback.is_finished(),
            State::Paused => false,
            State::Countdown(_) => true,
        };
        moving
            || self.spin.is_turning()
            || self.notice.is_some()
            || self.background.is_loading()
            || (self.state == State::Playing && !self.sparkles.is_empty())
    }

    /// Handles this frame's presses. `dt` is the frame time, used only for
    /// notices, sparkles and noticing a jump.
    /// Where the video is. During the lead-in it holds its first frame.
    fn video_s(&self) -> f64 {
        video_time(&self.song, self.position_s.max(self.start_s))
    }

    pub fn update(&mut self, presses: &[Press], dt: f64) -> Next {
        for &press in presses {
            if let Some(next) = self.handle(press) {
                return next;
            }
        }
        // The song stays paused during the count, so it runs on frame time.
        if let State::Countdown(before) = self.state {
            let left = before - dt;
            if beeps_between(before, left) {
                sound::cue(Cue::Countdown);
            }
            if left <= 0.0 {
                self.playback.set_paused(false);
                self.state = State::Playing;
            } else {
                self.state = State::Countdown(left);
            }
        }
        // The only clock: read once per frame, used for everything drawn.
        let previous_s = self.position_s;
        self.position_s = self.playback.position_s();
        let now_s = self.playback.now_s();
        let moved = self.position_s - previous_s;
        let expected = if self.state == State::Playing {
            dt
        } else {
            0.0
        };
        if (moved - expected).abs() > JUMP_S {
            self.jumped(now_s);
        }
        self.listen(now_s);
        if self.state == State::Playing {
            self.sparkles.update(dt);
        }
        // The record turns while the song plays, and slows to a stop when
        // it pauses (or the sparkles are turned off).
        if let Some(look) = &self.theme.records {
            let wanted = self.state == State::Playing
                && !self.playback.is_finished()
                && self.sparkles.level() != SparkleLevel::Off;
            self.spin.update(dt as f32, wanted, look);
        }
        if self.state == State::Playing && self.playback.is_finished() {
            return Next::Results;
        }
        self.choose_backdrop();

        if let Some(notice) = &mut self.notice {
            notice.left_s -= dt;
            if notice.left_s <= 0.0 {
                self.notice = None;
            }
        }
        if let Some(text) = self.background.take_notice() {
            self.show_notice(text);
        }
        Next::Stay
    }

    fn handle(&mut self, press: Press) -> Option<Next> {
        let finished = self.playback.is_finished();
        if let Some(menu) = &mut self.menu {
            let outcome = menu.update(press);
            let values = menu.values();
            return match outcome {
                MenuOutcome::Stay => None,
                MenuOutcome::Changed => {
                    self.apply(values);
                    None
                }
                MenuOutcome::Chosen(choice) => {
                    self.menu = None;
                    self.changed |= self.values() != self.values_when_paused;
                    match choice {
                        Choice::Resume if finished => Some(Next::Results),
                        Choice::Resume => {
                            self.resume();
                            None
                        }
                        Choice::Restart => Some(Next::Restart),
                        Choice::ChangePlayers => Some(Next::ChangePlayers),
                        Choice::Quit => Some(Next::Quit),
                    }
                }
            };
        }
        match (self.state, press.action) {
            (_, Action::Back | Action::Confirm) if finished => return Some(Next::Results),
            (State::Playing, Action::Pause | Action::Back) => self.pause(None),
            (State::Playing, Action::Confirm) => return self.skip(),
            (State::Countdown(_), Action::Pause | Action::Back) => self.pause(None),
            (_, Action::Background) => {
                self.background.cycle(self.video_s());
                self.settings.background = self.background.mode();
                self.changed = true;
            }
            _ => {}
        }
        None
    }

    /// A long intro or outro that can be skipped now (SPEC section 8,
    /// "Skipping").
    fn skip_now(&self) -> Option<Skip> {
        let offset_s = f64::from(self.settings.lyric_offset_ms) / 1000.0;
        let (start_s, end_s) = (self.start_s - offset_s, self.end_s() - offset_s);
        skip_at(&self.song, start_s, end_s, self.notes_s())
    }

    /// Skips the intro or outro, if one is on offer.
    fn skip(&mut self) -> Option<Next> {
        match self.skip_now()?.to {
            SkipTo::End => Some(Next::Results),
            SkipTo::Notes(to_s) => {
                // Back from note time to the song's own position.
                let offset_s = f64::from(self.settings.lyric_offset_ms) / 1000.0;
                self.playback.seek(to_s + offset_s);
                None
            }
        }
    }

    /// A pointer at `at`, over the pause menu (SPEC section 11, Pointing).
    /// Returns what a click there presses. Nothing points while singing.
    pub fn point(&mut self, at: (f32, f32)) -> Vec<Action> {
        match &mut self.menu {
            Some(menu) => menu.point(at),
            None => Vec::new(),
        }
    }

    /// The pause menu shows: sounds may play.
    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Stops the song and opens the menu. `lost`: what was unplugged.
    pub fn pause(&mut self, lost: Option<String>) {
        if let Some(menu) = &mut self.menu {
            if let Some(lost) = lost {
                menu.set_lost(lost);
            }
            return;
        }
        if self.playback.is_finished() {
            return;
        }
        self.playback.set_paused(true);
        self.state = State::Paused;
        sound::cue(Cue::Pause);
        let end_s = self.end_s();
        let options = MenuOptions {
            can_change_players: self.settings.can_change_players,
            has_vocals: self.has_vocals,
            scoring: self.settings.scoring,
            lost,
        };
        self.values_when_paused = self.values();
        self.menu = Some(PauseMenu::new(
            self.theme.clone(),
            self.values(),
            &self.song.title,
            strings::time_of(
                (self.position_s - self.start_s).max(0.0),
                end_s - self.start_s,
            ),
            options,
        ));
    }

    /// SPEC section 5: count down, then play on from the pause. What the
    /// mics heard while paused is left out.
    fn resume(&mut self) {
        self.jumped(self.playback.now_s());
        self.state = State::Countdown(COUNTDOWN_S);
        // The scratch backwards stands for the 3; 2 and 1 beep.
        sound::cue(Cue::Resume);
    }

    /// What the pause menu shows and changes.
    fn values(&self) -> Values {
        Values {
            background: self.settings.background,
            dimming: self.settings.dimming,
            sparkles: self.settings.sparkles,
            original_singer: self.settings.original_singer,
            lyric_offset_ms: self.settings.lyric_offset_ms,
        }
    }

    /// The pause menu changed something: it takes effect at once.
    fn apply(&mut self, values: Values) {
        let video_s = self.video_s();
        let s = &mut self.settings;
        if values.background != s.background {
            s.background = values.background;
            self.background.set_mode(values.background, video_s);
        }
        if values.sparkles != s.sparkles {
            s.sparkles = values.sparkles;
            self.sparkles.set_level(values.sparkles);
            self.visualiser.set_sparks(spark_share(values.sparkles));
            self.background
                .set_moving(values.sparkles != SparkleLevel::Off);
        }
        if values.original_singer != s.original_singer {
            s.original_singer = values.original_singer;
            self.playback
                .set_volume(Role::Vocals, volume(values.original_singer));
        }
        s.dimming = values.dimming;
        if values.lyric_offset_ms != s.lyric_offset_ms {
            s.lyric_offset_ms = values.lyric_offset_ms;
            // What was sung belongs to the old timing.
            self.jumped(self.playback.now_s());
        }
        // The backdrop of the new mode, while paused.
        self.choose_backdrop();
    }

    /// What goes behind the notes at this position.
    fn choose_backdrop(&mut self) {
        // Asked in any case: this also notices a video that won't play.
        self.backdrop = self.background.backdrop_at(self.video_s());
        if let Some(found) = self.cover_colors.as_ref().and_then(|c| c.try_recv().ok()) {
            self.cover_colors = None;
            match found {
                Ok(Some(palette)) => self.visualiser.set_colors(palette),
                Ok(None) => {}
                Err(error) => warn!("no colours from the cover: {error:#}"),
            }
        }
        if self.background.is_visualiser() {
            let t = self.position_s;
            let playback = &self.playback;
            let frame = self.visualiser.at(t, |out| playback.sound_around(t, out));
            self.backdrop = Some(Backdrop::Visualiser(frame));
        }
    }

    /// The settings, once the pause menu (or `V`) changed them: to save.
    pub fn take_changes(&mut self) -> Option<SingSettings> {
        std::mem::take(&mut self.changed).then_some(self.settings)
    }

    /// Where notes and lyrics are: the song position, moved by this song's
    /// lyric timing. Video and sound stay on the position itself.
    fn notes_s(&self) -> f64 {
        self.position_s - f64::from(self.settings.lyric_offset_ms) / 1000.0
    }

    fn end_s(&self) -> f64 {
        self.song
            .end_s
            .or(self.playback.duration_s())
            .unwrap_or_else(|| last_note_end_s(&self.song))
    }

    /// The position jumped (seek, rewind): what was sung before belongs to
    /// the old position, so the trails start over.
    fn jumped(&mut self, now_s: f64) {
        self.jumped_at_s = now_s;
        self.pops.clear();
        for singer in &mut self.singers {
            singer.sung.clear();
        }
    }

    /// Takes what each mic heard and adds it to that singer's blocks. Only
    /// while playing: during a pause or the countdown the song doesn't move.
    fn listen(&mut self, now_s: f64) {
        let mut heard = std::mem::take(&mut self.heard);
        let offset_s = f64::from(self.settings.lyric_offset_ms) / 1000.0;
        let notes_s = self.notes_s();
        for (index, singer) in self.singers.iter_mut().enumerate() {
            heard.clear();
            singer.mic.take(&mut heard);
            if self.state != State::Playing {
                continue;
            }
            let Some(lane) = self.lanes.iter().find(|l| l.singers.contains(&index)) else {
                continue;
            };
            for h in &heard {
                if h.at_s < self.jumped_at_s {
                    continue;
                }
                let song_s =
                    song_time_of(h.at_s, now_s, self.position_s, singer.delay_s) - offset_s;
                singer.sung.add(song_s, h.midi, h.loud, &lane.notes);
                if let Some(sheet) = self.sheets.get(singer.voice) {
                    singer.score.add(sheet, song_s, h.midi, h.loud);
                }
            }
            if let Some(newest_s) = singer.sung.newest_s() {
                let seen = notes_s - singer.delay_s - newest_s;
                singer.lag_s = if seen > singer.lag_s {
                    seen
                } else {
                    singer.lag_s + LAG_EASE * (seen - singer.lag_s)
                }
                .clamp(MIN_LAG_S, MAX_LAG_S);
            }
            singer.sung.forget_before(notes_s);
        }
        self.heard = heard;
    }

    /// A mic was plugged in: it gets the lowest free slot. Returns false if
    /// all four are taken.
    pub fn add_mic(&mut self, mic: Mic, text: &mut Text) -> bool {
        let Some(slot) = (0..4).find(|slot| !self.singers.iter().any(|s| s.slot == *slot)) else {
            return false;
        };
        self.show_notice(strings::mic_joined(slot, &mic.info.name));
        // A duet's newcomer takes the part with fewer singers.
        let on = |part: usize| self.singers.iter().filter(|s| s.part == part).count();
        let part = usize::from(self.song.is_duet() && on(1) < on(0));
        let sing = &self.theme.sing;
        let name = text.layout(
            strings::tr(strings::GUEST),
            TextStyle::new(sing.label_size, sing.label_weight),
        );
        let setup = SingerSetup {
            slot,
            mic,
            name: String::new(),
            difficulty: self.difficulties[slot],
            part,
        };
        let delay_s = self.delay_of(&setup.mic.info.name);
        let singer = new_singer(setup, name, &self.sheets, delay_s);
        self.singers.push(singer);
        self.singers.sort_by_key(|s| s.slot);
        self.rebuild_lanes(text);
        assign_voices(&mut self.singers, &self.lanes, &self.sheets);
        true
    }

    /// A mic was unplugged: its singer leaves; the others keep their slots.
    pub fn remove_mic(&mut self, device_id: u32, text: &mut Text) {
        let Some(index) = self.singers.iter().position(|s| s.mic.info.id == device_id) else {
            return;
        };
        let gone = self.singers.remove(index);
        let lost = strings::mic_lost(gone.slot, &gone.mic.info.name);
        self.show_notice(lost.clone());
        self.rebuild_lanes(text);
        // SPEC section 8: losing an active mic pauses, and says so.
        if self.state == State::Playing {
            self.pause(Some(lost));
        } else if let Some(menu) = &mut self.menu {
            menu.set_lost(lost);
        }
    }

    fn rebuild_lanes(&mut self, text: &mut Text) {
        let parts: Vec<usize> = self.singers.iter().map(|s| s.part).collect();
        self.lanes = build_lanes(&self.theme, &self.song, &parts, text);
        assign_voices(&mut self.singers, &self.lanes, &self.sheets);
    }

    /// Everyone's results, for the results screen. Highlights are picked
    /// after with `Results::pick_highlights`.
    pub fn results(&self) -> Results {
        let players = self
            .singers
            .iter()
            .map(|singer| PlayerResult {
                slot: singer.slot,
                voice: singer.voice,
                difficulty: singer.difficulty,
                outcome: singer.score.outcome(&self.sheets[singer.voice]),
                earned: highlights::earned(&self.sheets[singer.voice], &singer.score),
                highlight: None,
            })
            .collect();
        // SPEC section 7: four singers in a duet play part against part.
        let teams = (self.song.is_duet() && self.singers.len() == 4)
            .then(|| self.singers.iter().map(|s| s.voice.min(1)).collect());
        Results { players, teams }
    }

    /// The mics and their slots, back for the next song.
    pub fn into_mics(self) -> Vec<(usize, Mic)> {
        self.singers.into_iter().map(|s| (s.slot, s.mic)).collect()
    }

    pub fn has_mic(&self, device_id: u32) -> bool {
        self.singers.iter().any(|s| s.mic.info.id == device_id)
    }

    fn show_notice(&mut self, text: String) {
        self.notice = Some(Notice {
            text,
            block: None,
            left_s: NOTICE_S,
        });
    }

    /// `covers`: the pictures on the GPU, for the record's label.
    pub fn draw(
        &mut self,
        list: &mut DrawList,
        text: &mut Text,
        symbols: Symbols,
        covers: &mut Covers,
    ) {
        let t = self.notes_s();
        // Behind everything: the video, visualiser or picture, dimmed so the notes and
        // lyrics stay readable.
        list.backdrop = self.backdrop.clone();
        if list.backdrop.is_some() {
            let amount = volume(self.settings.dimming);
            list.rect(
                0.0,
                0.0,
                list.width,
                list.height,
                &Shape::filled(self.theme.sing.dim.faded(amount)),
            );
        } else {
            // A plain background: the theme's scene and cabinet, if any.
            let area = (0.0, 0.0, list.width, list.height);
            let left = (list.width - 1280.0) / 2.0;
            neon::draw_scene(list, &self.theme.sing.scene, (left, list.top_offset()));
            if let Some(cabinet) = &self.theme.cabinet {
                neon::draw_cabinet(list, cabinet, area);
            }
        }
        self.golden_hit = false;
        // Next, while nothing else borrows `self`: it may shape new lines.
        self.draw_lyrics(list, text, t);

        let theme = &self.theme;
        let sing = &theme.sing;
        list.clear = sing.background;
        let top = list.top_offset();

        if let Some(notice) = &mut self.notice {
            let block = notice.block.get_or_insert_with(|| {
                text.layout(
                    &notice.text,
                    TextStyle::new(sing.notice_size, sing.title_weight),
                )
            });
            text.draw(
                list,
                block,
                list.width - sing.title_x - block.width,
                sing.title_y + top,
                |_| sing.notice,
            );
        }

        // With records, one right of the title (or left of it, for a title
        // on the left), the song's cover on its label.
        let record_room = theme
            .records
            .as_ref()
            .map_or(0.0, |r| r.singing_size + r.singing_gap);
        let title_x = if sing.title_right {
            list.width - sing.title_x - self.title.width - record_room
        } else {
            sing.title_x + record_room
        };
        if let Some(look) = &theme.records {
            let centre_x = if sing.title_right {
                list.width - sing.title_x - look.singing_size / 2.0
            } else {
                sing.title_x + look.singing_size / 2.0
            };
            let centre = (centre_x, sing.title_y + top + self.title.height / 2.0);
            let mut uploads = Vec::new();
            let slot = self
                .cover
                .as_ref()
                .and_then(|c| covers.slot(&Picture::Cover(c.clone()), &mut uploads));
            list.cover_uploads.extend(uploads);
            let at = (centre, look.singing_size, look.label);
            records::draw(
                list,
                look,
                at,
                records::cover(look, slot),
                self.spin.angle,
                1.0,
            );
        }
        if let Some(shadow) = sing.shadow.0 {
            let y = sing.title_y + top + sing.shadow_offset * 0.75;
            text.draw(list, &self.title, title_x, y, |_| shadow);
        }
        text.draw(list, &self.title, title_x, sing.title_y + top, |_| {
            sing.title
        });

        // The note area.
        let now_x = list.width * NOW_LINE_AT;
        let pps = f64::from(self.settings.speed.pixels_per_second());
        let sparkle_theme = &theme.sparkles;
        let lane_h = lane_height(theme, self.lanes.len());
        let mut most_visible: f32 = 0.0;
        for (index, lane) in self.lanes.iter().enumerate() {
            let lane_top = sing.lane_top + top + index as f32 * (lane_h + sing.lane_gap);
            let alpha = note_area_visibility(&lane.notes, self.start_s, t);
            most_visible = most_visible.max(alpha);
            if alpha <= 0.0 {
                continue;
            }
            let geometry = LaneGeometry {
                top: lane_top,
                height: lane_h,
                now_x,
                pps,
                time_s: t,
            };
            draw_lane(list, theme, lane, &geometry, alpha);
            if sing.lane_rule > 0.0 {
                let rule = Shape::filled(lane.color).faded(alpha);
                list.rect(0.0, lane_top, list.width, sing.lane_rule, &rule);
            }
            // The sung blocks, the words on them, then the markers.
            let mut hitting_gold = [false; 4];
            for &index in &lane.singers {
                if let Some(singer) = self.singers.get(index) {
                    hitting_gold[singer.slot.min(3)] = draw_blocks(
                        list,
                        theme,
                        lane,
                        (index, singer),
                        &geometry,
                        &mut self.blocks,
                    );
                }
            }
            if self.settings.syllables {
                draw_syllables(
                    list,
                    text,
                    theme,
                    lane,
                    &geometry,
                    alpha,
                    &mut self.syllables,
                );
            }
            for &index in &lane.singers {
                let Some(singer) = self.singers.get(index) else {
                    continue;
                };
                let golden = draw_marker(list, theme, lane, singer, &geometry)
                    .filter(|_| hitting_gold[singer.slot.min(3)]);
                if self.state != State::Playing {
                    continue;
                }
                // SPEC section 8: sparkles stream from the marker while a
                // golden note is hit, and burst when it was hit as a whole.
                let drift = (pps * SPARK_DRIFT) as f32;
                if let Some((x, y)) = golden {
                    self.golden_hit = true;
                    self.sparkles
                        .stream(singer.slot, x, y, t, drift, sparkle_theme);
                }
                let tip_s = t - singer.delay_s - singer.lag_s;
                if let Some((note, x, y)) =
                    finished_golden_note(lane, singer, &self.sheets, tip_s, &geometry)
                    && self.burst[singer.slot.min(3)] != Some(note)
                {
                    self.burst[singer.slot.min(3)] = Some(note);
                    self.sparkles.burst(x, y, drift, sparkle_theme);
                }
            }
            let mut label_x = sing.label_x;
            let label_y = lane_top - sing.label_above;
            let tagged = sing.tag_height > 0.0;
            for &index in &lane.singers {
                let Some(singer) = self.singers.get_mut(index) else {
                    continue;
                };
                let outcome = singer.score.outcome(&self.sheets[singer.voice]);
                let points = outcome.total;
                // A new perfect line: "Perfect!" over the lane.
                if outcome.lines_perfect > singer.perfect_lines {
                    singer.perfect_lines = outcome.lines_perfect;
                    if sing.perfect_size > 0.0 {
                        self.pops.push(Pop {
                            lane: index_of_lane(&self.lanes, lane.voice),
                            at_s: self.position_s,
                        });
                    }
                }
                if singer
                    .shown
                    .as_ref()
                    .is_none_or(|(shown, _)| *shown != points)
                {
                    let style = TextStyle::new(sing.score_size, sing.score_weight);
                    singer.shown = Some((points, text.layout(&strings::points(points), style)));
                }
                let slot = singer.slot.min(3);
                let name = &singer.name;
                let score = singer.shown.as_ref().map(|(_, s)| s).filter(|_| {
                    // Scoring off: names only (SPEC section 8).
                    self.settings.scoring
                });
                let crown_w = if singer.crowned {
                    sing.crown_width + sing.crown_gap
                } else {
                    0.0
                };
                let r = &theme.results;
                let crown = |list: &mut DrawList, x: f32, mid: f32| {
                    let h = sing.crown_width * 56.0 / 80.0;
                    list.crown(
                        (x, mid - h / 2.0),
                        sing.crown_width,
                        0.0,
                        (r.crown.faded(alpha), r.crown_band.faded(alpha)),
                        (0.0, r.crown_glow_color),
                    );
                };
                if tagged {
                    // A tag in the player's colour, sitting on the lane.
                    let inner =
                        crown_w + name.width + score.map_or(0.0, |s| sing.label_gap + s.width);
                    let w = inner + 2.0 * sing.tag_padding;
                    let h = sing.tag_height;
                    let y = lane_top - h;
                    let fill = theme.players.colors[slot].faded(alpha);
                    let r = sing.tag_radius.min(h / 2.0);
                    list.rect(label_x, y, w, h, &Shape::rounded(fill, r));
                    list.rect(label_x, y + h - r, w, r, &Shape::filled(fill));
                    let ink = theme.players.on_color.faded(alpha);
                    let mut x = label_x + sing.tag_padding;
                    let mid = y + h / 2.0;
                    if singer.crowned {
                        crown(list, x, mid);
                        x += crown_w;
                    }
                    text.draw(list, name, x, mid - name.height / 2.0, |_| ink);
                    x += name.width + sing.label_gap;
                    if let Some(score) = score {
                        text.draw(list, score, x, mid - score.height / 2.0, |_| ink);
                    }
                    label_x += w + sing.label_gap;
                    continue;
                }
                let color = theme.players.label[slot].faded(alpha);
                if singer.crowned {
                    crown(list, label_x, label_y + name.height / 2.0);
                    label_x += crown_w;
                }
                text.draw(list, name, label_x, label_y, |_| color);
                label_x += name.width + sing.label_gap;
                match score {
                    Some(score) => {
                        text.draw(list, score, label_x, label_y, |_| color);
                        label_x += score.width + sing.label_gap * 3.0;
                    }
                    None => label_x += sing.label_gap * 2.0,
                }
            }
            if lane.singers.is_empty()
                && let Some(label) = &lane.label
            {
                let color = lane.color.faded(alpha);
                text.draw(
                    list,
                    label,
                    sing.label_x,
                    lane_top - sing.label_above,
                    |_| color,
                );
            }
        }
        crate::screens::sparkles::draw_at(list, &self.sparkles, sparkle_theme, (0.0, 0.0));
        let now_s = self.position_s;
        draw_pops(
            list,
            text,
            theme,
            (&self.perfect, &mut self.pops),
            now_s,
            (lane_h, top),
        );
        if most_visible > 0.0 {
            let width = theme.notes.now_line_width;
            let area_bottom = sing.lane_bottom + top;
            list.rect(
                now_x - width / 2.0,
                sing.lane_top + top,
                width,
                area_bottom - sing.lane_top - top,
                &Shape::rounded(theme.notes.now_line, width / 2.0).faded(most_visible),
            );
        }

        // Progress along the song.
        let end_s = self.end_s();
        let t = self.position_s;
        let progress = if end_s > self.start_s {
            ((t - self.start_s) / (end_s - self.start_s)).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let bar_y = list.height - sing.progress_height;
        list.rect(
            0.0,
            bar_y,
            list.width,
            sing.progress_height,
            &Shape::filled(sing.progress_track),
        );
        let done = (0.0, bar_y, list.width * progress, sing.progress_height);
        neon::progress(list, theme, done);

        // A long intro or outro: a button to skip it, at the bottom right
        // of the note area, which is empty then.
        if self.state == State::Playing
            && let Some(skip) = self.skip_now()
        {
            let alpha = (skip.shown_s.min(skip.left_s) / SKIP_FADE_S).clamp(0.0, 1.0) as f32;
            let words = match skip.to {
                SkipTo::Notes(_) => strings::tr(strings::SKIP_INTRO),
                SkipTo::End => strings::tr(strings::SKIP_OUTRO),
            };
            let theme = &self.theme;
            let w = &theme.widgets;
            self.skip_caps.prepare(text, theme, symbols);
            let cap = self.skip_caps.get(Glyph::Action(Action::Confirm));
            let style = widgets::button_style(theme, ButtonKind::Secondary);
            let label = self.skip_labels.get(text, words, style);
            let width = label.width + 2.0 * w.control_padding + widgets::key_room(theme, cap);
            let rect = Rect::new(
                list.width - theme.sing.title_x - width,
                theme.sing.lane_bottom + top - w.control_height,
                width,
                w.control_height,
            );
            widgets::keyed_button(
                list,
                text,
                theme,
                rect,
                (label, cap),
                ButtonKind::Secondary,
                false,
                alpha,
            );
        }

        // The menu while paused, or the count to resume over the notes.
        if let Some(menu) = &mut self.menu {
            menu.draw(list, text, symbols);
            return;
        }
        let message = match self.state {
            State::Playing => None,
            State::Paused => Some(&self.paused),
            State::Countdown(left) => {
                let digit = (left.ceil() as usize).clamp(1, 3);
                Some(&self.countdown[digit - 1])
            }
        };
        if let Some(block) = message {
            let middle = (sing.lane_top + sing.lane_bottom) / 2.0 + top;
            text.draw(
                list,
                block,
                (list.width - block.width) / 2.0,
                middle - block.height / 2.0,
                |_| theme.ui.text,
            );
        }
    }

    fn draw_lyrics(&mut self, list: &mut DrawList, text: &mut Text, t: f64) {
        let theme = &self.theme;
        let sing = &theme.sing;
        let top = list.top_offset();
        let max_width = list.width - 2.0 * sing.lyrics_margin;
        let (current, next) = lyrics::current_and_next(&self.phrases, t);

        let current_style = TextStyle::new(theme.lyrics.size, theme.lyrics.weight)
            .with_line_height(sing.line_height);
        let next_style = TextStyle::new(theme.lyrics.next_size, sing.next_weight)
            .with_line_height(sing.next_line_height);
        shape_line(
            &mut self.current,
            current,
            &self.phrases,
            current_style,
            max_width,
            text,
        );
        shape_line(
            &mut self.next,
            next,
            &self.phrases,
            next_style,
            max_width,
            text,
        );

        if let (Some(index), Some(shaped)) = (current, &self.current) {
            let phrase = &self.phrases[index];
            let (sung_color, who) = if phrase.is_together() {
                (theme.notes.gold, self.who.last())
            } else {
                let voice = phrase.voices.first().copied().unwrap_or(0);
                (self.voice_color(voice), self.who.get(voice))
            };
            // The tag is for duets; a solo song has only one singer.
            if self.song.is_duet()
                && let Some(who) = who
            {
                let x = (list.width - who.width) / 2.0;
                let y = sing.who_y + top;
                if sing.who_tag_height > 0.0 {
                    let w = who.width + 2.0 * sing.who_tag_padding;
                    let h = sing.who_tag_height;
                    let tag = Shape::rounded(sung_color, theme.ui.key_radius.min(h / 2.0));
                    list.rect((list.width - w) / 2.0, y, w, h, &tag);
                    let ink = theme.players.on_color;
                    text.draw(list, who, x, y + (h - who.height) / 2.0, |_| ink);
                } else {
                    text.draw(list, who, x, y, |_| sung_color);
                }
            }
            let sung = lyrics::sung_count(phrase, t);
            let active = lyrics::active(phrase, t);
            let lift = theme.lyrics.active_lift;
            let lifted = |syllable: usize| {
                if Some(syllable) == active { lift } else { 0.0 }
            };
            let block = &shaped.block;
            let x = (list.width - block.width) / 2.0;
            let y = sing.line_y + top;
            if let Some(shadow) = sing.shadow.0 {
                let at = (x, y + sing.shadow_offset);
                text.draw_lifted(list, block, at, |_| shadow, lifted);
            }
            text.draw_lifted(
                list,
                block,
                (x, y),
                |syllable| {
                    if syllable < sung {
                        sung_color
                    } else {
                        theme.ui.text
                    }
                },
                lifted,
            );
        }
        if let Some(shaped) = &self.next {
            let block = &shaped.block;
            let x = (list.width - block.width) / 2.0;
            let y = sing.next_y + top;
            if let Some(shadow) = sing.shadow.0 {
                let offset = sing.shadow_offset * 0.75;
                text.draw(list, block, x, y + offset, |_| shadow);
            }
            text.draw(list, block, x, y, |_| theme.ui.text_soft);
        }
    }

    fn voice_color(&self, voice: usize) -> Rgba {
        self.lanes
            .iter()
            .find(|lane| lane.voice == voice)
            .map_or(self.theme.players.colors[0], |lane| lane.color)
    }
}

/// A duet part's name: `#P1` and so on, else "Part 1".
fn voice_name(song: &Song, index: usize) -> String {
    let voice = &song.voices[index];
    voice
        .name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| strings::part(voice.number))
}

/// How tall a semitone and a note bar are in a lane `height` high, for
/// notes spanning `range` semitones: the theme's sizes, or smaller so the
/// whole range fits without the view moving, but never below the theme's
/// least. The bars shrink in step down to their own least, and half a bar
/// is kept free at the top and bottom: `height = range * semitone + bar`.
fn note_sizes(theme: &Theme, height: f32, range: i32) -> (f32, f32) {
    let sing = &theme.sing;
    let most = theme.notes.bar_height;
    let least = theme.notes.min_bar_height.min(most);
    let range = range.max(0) as f32;
    let mut semitone = height / (range + most / sing.semitone);
    if semitone * most / sing.semitone < least {
        semitone = (height - least) / range.max(1.0);
    }
    let semitone = semitone.clamp(sing.min_semitone.min(sing.semitone), sing.semitone);
    (semitone, (semitone * most / sing.semitone).max(least))
}

/// Height of each lane in design units.
fn lane_height(theme: &Theme, lanes: usize) -> f32 {
    let sing = &theme.sing;
    let total = sing.lane_bottom - sing.lane_top;
    if lanes > 1 {
        (total - sing.lane_gap) / 2.0
    } else {
        total
    }
}

/// Shapes a lyric line when it changes, shrinking it to fit the width.
fn shape_line(
    slot: &mut Option<ShapedLine>,
    phrase: Option<usize>,
    phrases: &[Phrase],
    style: TextStyle,
    max_width: f32,
    text: &mut Text,
) {
    let Some(index) = phrase else {
        *slot = None;
        return;
    };
    if slot
        .as_ref()
        .is_some_and(|s| s.phrase == index && s.max_width == max_width)
    {
        return;
    }
    let spans: Vec<(&str, usize)> = phrases[index]
        .syllables
        .iter()
        .enumerate()
        .map(|(i, s)| (s.text.as_str(), i))
        .collect();
    let mut block = text.layout_spans(&spans, style);
    if block.width > max_width && block.width > 0.0 {
        let factor = max_width / block.width;
        let smaller = TextStyle {
            size: style.size * factor,
            ..style
        };
        block = text.layout_spans(&spans, smaller);
    }
    *slot = Some(ShapedLine {
        phrase: index,
        max_width,
        block,
    });
}

struct LaneGeometry {
    top: f32,
    height: f32,
    now_x: f32,
    pps: f64,
    time_s: f64,
}

impl LaneGeometry {
    fn x_of(&self, time_s: f64) -> f32 {
        self.now_x + ((time_s - self.time_s) * self.pps) as f32
    }
}

/// Where a pitch sits in a lane, in design units from the top.
fn lane_y(lane: &Lane, g: &LaneGeometry, pitch: f64) -> f32 {
    let bar = lane.bar;
    let usable = g.height - bar;
    let height = lane.view.height_of(pitch, g.time_s) as f32;
    g.top + bar / 2.0 + (1.0 - height) * usable
}

/// A singer's blocks, in their slot's colour (rule 8). Singers who share a
/// lane each get their part of the bar's height (SPEC section 8). True
/// while a golden note is being hit.
fn draw_blocks(
    list: &mut DrawList,
    theme: &Theme,
    lane: &Lane,
    (index, singer): (usize, &Singer),
    g: &LaneGeometry,
    blocks: &mut Vec<SungBlock>,
) -> bool {
    let notes = &theme.notes;
    let gap = theme.sing.note_gap;
    let slot = singer.slot.min(3);
    let color = theme.players.colors[slot];
    let bar = lane.bar;
    let sharing = lane.singers.len().max(1);
    let place = lane.singers.iter().position(|&s| s == index).unwrap_or(0);
    let height = bar / sharing as f32;
    let radius = lane.bar_radius / sharing as f32;
    // Drawn up to a moment a little behind the newest pitch, so the
    // blocks grow evenly although pitch arrives in bursts.
    let tip_s = g.time_s - singer.delay_s - singer.lag_s;
    singer.sung.blocks_until(tip_s, &lane.notes, blocks);
    for block in blocks.iter() {
        let x = g.x_of(block.start_s);
        let mut end_x = g.x_of(block.end_s);
        // Not past the end of the note's bar.
        if let Some(note) = lane.notes.notes.get(block.note) {
            end_x = end_x.min(g.x_of(note.end_s) - gap);
        }
        if end_x <= x {
            continue;
        }
        let top = lane_y(lane, g, block.pitch) - bar / 2.0 + place as f32 * height;
        // Gold means golden notes (rule 8): hit, they fill in gold.
        let fill = match (block.on_note, block.golden) {
            (true, true) => notes.gold,
            (true, false) => color,
            (false, _) => color.faded(notes.off_note_opacity),
        };
        let shape = Shape::rounded(fill, radius.min((end_x - x) / 2.0));
        list.rect(x, top, end_x - x, height, &shape);
    }
    // The newest block reaches the tip.
    blocks
        .last()
        .is_some_and(|b| b.golden && b.on_note && tip_s - b.end_s < GOLD_STREAM_GAP_S)
}

/// A singer's marker on the "now" line while they are heard, and where it
/// is. Its shape and colour go by slot (rule 8).
fn draw_marker(
    list: &mut DrawList,
    theme: &Theme,
    lane: &Lane,
    singer: &Singer,
    g: &LaneGeometry,
) -> Option<(f32, f32)> {
    let notes = &theme.notes;
    let slot = singer.slot.min(3);
    let color = theme.players.colors[slot];
    let tip_s = g.time_s - singer.delay_s - singer.lag_s;
    let pitch = singer.sung.marker_at(tip_s)?;
    let y = lane_y(lane, g, pitch);
    let shape = MarkerShape::for_slot(slot);
    list.marker(
        (g.now_x, y),
        notes.marker_size,
        shape,
        notes.marker,
        notes.marker_glow,
        color,
    );
    // Arcade: the player's colour inside a ring of the marker colour.
    if notes.marker_ring > 0.0 {
        let inner = (notes.marker_size - 2.0 * notes.marker_ring).max(0.0);
        list.marker((g.now_x, y), inner, shape, color, 0.0, color);
    }
    Some((g.now_x, y))
}

/// A golden note of this lane that has just ended and that `singer` hit as
/// a whole: its index in the lane, and where its burst goes (the marker).
fn finished_golden_note(
    lane: &Lane,
    singer: &Singer,
    sheets: &[Sheet],
    tip_s: f64,
    g: &LaneGeometry,
) -> Option<(usize, f32, f32)> {
    let sheet = sheets.get(singer.voice)?;
    let (index, note) = lane.notes.notes.iter().enumerate().find(|(_, n)| {
        n.kind.is_golden() && n.end_s <= tip_s && tip_s - n.end_s < BURST_WITHIN_S
    })?;
    let scored = sheet.note_at((note.start_s + note.end_s) / 2.0)?;
    (singer.score.fraction(sheet, scored) >= WHOLE_NOTE)
        .then(|| (index, g.now_x, lane_y(lane, g, f64::from(note.pitch))))
}

/// Whether the count before resuming reaches a new number (2 or 1) as it
/// goes from `before` to `after` seconds left.
fn beeps_between(before: f64, after: f64) -> bool {
    after > 0.0 && after.ceil() < before.ceil()
}

/// A new singer in `slot`, scored against the first voice until the lanes
/// say otherwise.
fn new_singer(setup: SingerSetup, name: TextBlock, sheets: &[Sheet], delay_s: f64) -> Singer {
    let SingerSetup {
        slot,
        mic,
        difficulty,
        part,
        ..
    } = setup;
    Singer {
        slot,
        mic,
        name,
        part,
        sung: Sung::new(difficulty.tolerance()),
        difficulty,
        voice: 0,
        score: Score::new(&sheets[0], difficulty),
        shown: None,
        perfect_lines: 0,
        crowned: false,
        lag_s: START_LAG_S,
        delay_s,
    }
}

/// Each singer is scored against their lane's voice. A singer whose voice
/// changed (a mic joined or left) starts that voice afresh.
fn assign_voices(singers: &mut [Singer], lanes: &[Lane], sheets: &[Sheet]) {
    for (index, singer) in singers.iter_mut().enumerate() {
        let voice = lanes
            .iter()
            .find(|l| l.singers.contains(&index))
            .map_or(0, |l| l.voice)
            .min(sheets.len() - 1);
        if voice != singer.voice {
            singer.voice = voice;
            singer.score = Score::new(&sheets[voice], singer.difficulty);
        }
    }
}

/// The lanes for this many singers, SPEC section 8.
fn build_lanes(theme: &Theme, song: &Song, parts: &[usize], text: &mut Text) -> Vec<Lane> {
    let sing = &theme.sing;
    let specs = lanes(song.voices.len(), parts);
    let height = lane_height(theme, specs.len());
    let label_style = TextStyle::new(sing.label_size, sing.label_weight);
    specs
        .into_iter()
        .filter_map(|spec| {
            let voice = song.voices.get(spec.voice)?;
            let timed = TimedVoice::new(song, voice);
            let label = song
                .is_duet()
                .then(|| text.layout(&voice_name(song, spec.voice), label_style));
            let (semitone, bar) = note_sizes(theme, height, timed.pitch_range());
            let span = f64::from((height - bar) / semitone);
            Some(Lane {
                voice: spec.voice,
                singers: spec.singers,
                view: PitchView::new(&timed, span),
                bar,
                bar_radius: theme.notes.bar_radius * bar / theme.notes.bar_height,
                notes: timed,
                color: theme.players.colors[spec.voice.min(3)],
                label,
            })
        })
        .collect()
}

fn draw_lane(list: &mut DrawList, theme: &Theme, lane: &Lane, g: &LaneGeometry, alpha: f32) {
    let sing = &theme.sing;
    let notes = &theme.notes;
    let bar = lane.bar;
    let y_of = |pitch: f64| lane_y(lane, g, pitch);
    // Over a video, picture or the visualiser: a shade with soft edges.
    if list.backdrop.is_some() && notes.lane_shade.a > 0.0 {
        let soft = notes.lane_shade_edge;
        let shade = Shape::filled(notes.lane_shade).with_glow(soft, notes.lane_shade);
        // Its ends are outside the window.
        let width = list.width + 2.0 * soft;
        list.rect(-soft, g.top, width, g.height, &shade.faded(alpha));
    }
    if notes.lane_background.a > 0.0 {
        list.rect(
            0.0,
            g.top,
            list.width,
            g.height,
            &Shape::filled(notes.lane_background).faded(alpha),
        );
    }

    // Horizontal pitch lines, every few semitones.
    let every = sing.pitch_line_every.max(1);
    let low = lane.view.low_at(g.time_s);
    let line = Shape::filled(notes.pitch_line).faded(alpha);
    let first = (low.ceil() as i32).div_euclid(every) * every;
    let mut pitch = first;
    while f64::from(pitch) <= low + lane.view.span {
        if f64::from(pitch) >= low {
            list.rect(0.0, y_of(f64::from(pitch)) - 0.5, list.width, 1.0, &line);
        }
        pitch += every;
    }

    // A thin mark where each line ends.
    let mark = Shape::filled(notes.phrase_line).faded(alpha);
    for &end_s in &lane.notes.line_ends_s {
        let x = g.x_of(end_s);
        if x >= 0.0 && x <= list.width {
            list.rect(x, g.top, 1.0, g.height, &mark);
        }
    }

    // The notes that are on screen.
    for note in &lane.notes.notes {
        let x = g.x_of(note.start_s);
        if x > list.width {
            break;
        }
        let width = ((note.end_s - note.start_s) * g.pps) as f32 - sing.note_gap;
        // A very short note stays visible, without covering the next.
        let width = width.max(bar / 2.0);
        if x + width < 0.0 {
            continue;
        }
        let golden = note.kind.is_golden();
        let (track, edge) = if golden {
            (notes.gold_track, notes.gold)
        } else {
            (notes.track, notes.edge)
        };
        let mut shape = Shape::rounded(track, lane.bar_radius.min(width / 2.0))
            .with_outline(notes.outline, edge);
        match note.kind {
            NoteKind::Rap | NoteKind::GoldenRap => shape = shape.with_hatch(sing.hatch_spacing),
            // Freestyle is never scored: hatched and fainter.
            NoteKind::Freestyle => {
                shape = shape.with_hatch(sing.hatch_spacing).faded(0.6);
            }
            NoteKind::Normal | NoteKind::Golden => {}
        }
        let y = y_of(f64::from(note.pitch));
        list.rect(x, y - bar / 2.0, width, bar, &shape.faded(alpha));
    }
}

/// "Syllables on the notes": each bar's syllable inside it. One longer than
/// its bar goes on past the end, smaller if it would reach the next note.
fn draw_syllables(
    list: &mut DrawList,
    text: &mut Text,
    theme: &Theme,
    lane: &Lane,
    g: &LaneGeometry,
    alpha: f32,
    cache: &mut TextCache,
) {
    let d = &theme.defaults;
    let gap = theme.sing.note_gap;
    let notes = &lane.notes.notes;
    for (i, (note, syllable)) in notes.iter().zip(&lane.notes.syllables).enumerate() {
        let x = g.x_of(note.start_s);
        if x > list.width {
            break;
        }
        let bar_width = g.x_of(note.end_s) - gap - x;
        let room = notes
            .get(i + 1)
            .map_or(f32::INFINITY, |next| g.x_of(next.start_s) - gap - x);
        // Off the left edge, even if it goes on past its bar.
        if syllable.is_empty() || x + bar_width.max(room.min(list.width)) < 0.0 {
            continue;
        }
        let full = TextStyle::new(d.syllable_size, d.syllable_weight);
        let width = cache.get(text, syllable, full).width;
        let size = syllable_size(d.syllable_size, d.syllable_min_size, width, room);
        let block = cache.get(text, syllable, TextStyle::new(size, d.syllable_weight));
        let x = x + ((bar_width - block.width) / 2.0).max(0.0);
        let y = lane_y(lane, g, f64::from(note.pitch)) - block.height / 2.0;
        // A dark edge, so it reads on any bar, fill and background.
        let edge = d.syllable_edge.faded(alpha);
        let out = d.syllable_edge_width;
        for (dx, dy) in EDGE_AROUND {
            text.draw(list, block, x + dx * out, y + dy * out, |_| edge);
        }
        text.draw(list, block, x, y, |_| d.syllable.faded(alpha));
    }
}

/// Where the copies that make a syllable's edge go, in edge widths.
const EDGE_AROUND: [(f32, f32); 8] = [
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
    (0.7, 0.7),
    (-0.7, 0.7),
    (0.7, -0.7),
    (-0.7, -0.7),
];

/// The size for a syllable `width` wide at `full` size, with `room` until
/// the next note: smaller to fit, but never below `least`. In half steps,
/// so few sizes are laid out.
fn syllable_size(full: f32, least: f32, width: f32, room: f32) -> f32 {
    if width <= room {
        return full;
    }
    ((full * room / width) * 2.0).floor().max(least * 2.0) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_shrink_so_the_range_fits() {
        for theme in [Theme::clean(), Theme::arcade(), Theme::jukebox()] {
            let (sing, notes) = (&theme.sing, &theme.notes);
            // A narrow song gets the theme's sizes.
            let sizes = note_sizes(&theme, 378.0, 8);
            assert_eq!(sizes, (sing.semitone, notes.bar_height));
            // A wider one fills the lane exactly, bars shrinking in step
            // and then staying at their least.
            for (height, range) in [(400.0, 24), (168.0, 12), (168.0, 20)] {
                let (semitone, bar) = note_sizes(&theme, height, range);
                assert!(semitone < sing.semitone);
                assert!(bar >= notes.min_bar_height && bar < notes.bar_height);
                assert!((range as f32 * semitone + bar - height).abs() < 1e-3);
            }
            // But not below the minimum: then the view glides.
            let (semitone, _) = note_sizes(&theme, 168.0, 40);
            assert_eq!(semitone, sing.min_semitone);
        }
    }

    #[test]
    fn long_syllables_shrink_to_their_room() {
        assert_eq!(syllable_size(20.0, 13.0, 40.0, f32::INFINITY), 20.0);
        assert_eq!(syllable_size(20.0, 13.0, 40.0, 40.0), 20.0);
        assert_eq!(syllable_size(20.0, 13.0, 40.0, 33.0), 16.5);
        assert_eq!(syllable_size(20.0, 13.0, 40.0, 5.0), 13.0);
    }

    #[test]
    fn a_song_that_fits_never_glides() {
        let theme = Theme::clean();
        let mut text = String::from("#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n");
        // A 22-semitone range over lines far apart in pitch.
        for (i, pitch) in [-8, 14, -8, 14].iter().enumerate() {
            text.push_str(&format!(": {} 4 {pitch} a\n- {}\n", i * 40, i * 40 + 20));
        }
        text.push_str("E\n");
        let song = crate::song::parse(text.as_bytes()).expect("parses").song;
        let timed = TimedVoice::new(&song, &song.voices[0]);
        let height = lane_height(&theme, 2);
        let (semitone, bar) = note_sizes(&theme, height, timed.pitch_range());
        let view = PitchView::new(&timed, f64::from((height - bar) / semitone));
        for t in [0.0, 3.0, 6.0, 9.0] {
            assert!(
                (view.low_at(t) + 8.0).abs() < 1e-6,
                "{t}: {}",
                view.low_at(t)
            );
        }
    }

    #[test]
    fn the_count_beeps_on_two_and_one() {
        let mut beeps = Vec::new();
        let mut left = COUNTDOWN_S;
        while left > 0.0 {
            let after = left - 1.0 / 60.0;
            if beeps_between(left, after) {
                beeps.push(after.ceil() as u32);
            }
            left = after;
        }
        assert_eq!(beeps, [2, 1]);
    }
}
