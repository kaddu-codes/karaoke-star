//! The game: songs → players → singing → results → songs (SPEC section 8).
//! The start screen (milestone 11) will come first. Settings open from the
//! song list; what they change is applied here, at once.
//!
//! `karaoke-star sing <song>` runs the same loop for one song, without the
//! players screen, leaving after its results.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use sdl3::event::Event;
use sdl3::keyboard::Keycode;
use tracing::{info, warn};

use crate::app;
use crate::audio::effects::Effects;
use crate::audio::mic::{self, Mic, MicInfo};
use crate::audio::{self, Playback, Role, TrackFile};
use crate::crown::Crown;
use crate::devshot::DevShot;
use crate::gpu::draw::DrawList;
use crate::gpu::text::Text;
use crate::input::pointing::Pointer;
use crate::input::{Action, Device, Input, Press};
use crate::library::files::{Lookup, find_file};
use crate::library::thumbs::{Picture, Thumbs};
use crate::library::{self, LibraryEvent, LibrarySong};
use crate::play::tracks_for_song;
use crate::scoring::Difficulty;
use crate::screens::covers::Covers;
use crate::screens::players::{PlayersNext, PlayersScreen};
use crate::screens::results::{PlayerInfo, ResultsInfo, ResultsNext, ResultsScreen};
use crate::screens::settings::{Facts, SettingsNext, SettingsScreen};
use crate::screens::sing::background::BackgroundFiles;
use crate::screens::sing::singers::default_part;
use crate::screens::sing::{Next, Results, SingScreen, SingSettings, SingerSetup};
use crate::screens::songs::{SongsNext, SongsScreen};
use crate::screens::start::{NowPlaying, StartNext, StartScreen};
use crate::screens::wii_setup::{SetupNext, WiiSetup};
use crate::sing::{MicChoice, SingOptions, chosen};
use crate::song::identity::identity;
use crate::song::{self, Song};
use crate::sound;
use crate::store::Paths;
use crate::store::records::{self, Performance, Records, Seat};
use crate::store::settings::{self, Settings, SparkleLevel, ThemeName, volume};
use crate::store::writer::{self, Write, Writer};
use crate::strings;
use crate::theme::{Rgba, Theme};
use crate::tune::Tune;
use crate::ui::edge_scroll::EdgeScroll;
use crate::ui::{Rect, motion, neon};

/// While nothing moves, wake up this often anyway.
const IDLE_WAIT: Duration = Duration::from_millis(250);
/// With a Wii Remote connected: its pointer appears without a delay.
const POINTER_WAIT: Duration = Duration::from_millis(15);
/// SPEC section 8: idle this long in the song list, back to the start.
const BACK_TO_START_AFTER: Duration = Duration::from_secs(5 * 60);
/// How long the preview takes to fade in to its volume.
const PREVIEW_FADE_S: f32 = 1.0;

/// How the game starts.
pub enum Start {
    /// The song list.
    Songs,
    /// One song, then leave: `karaoke-star sing`.
    OneSong(PathBuf, SingOptions),
}

/// What is on screen.
enum Showing {
    Start(Box<StartScreen>),
    Songs,
    Settings(Box<SettingsScreen>),
    Players(Box<PlayersScreen>),
    Singing(Box<SingScreen>),
    /// The results, holding the mics (and their slots) for what comes next.
    Results(Box<ResultsScreen>, Vec<(usize, Mic)>),
    /// The Wii Remote pointer's setup, opened from the settings, which it
    /// goes back to.
    WiiSetup(Box<WiiSetup>, Box<SettingsScreen>),
}

/// A song ready to sing: its notes, files and identity.
struct Prepared {
    song: Song,
    hash: String,
    tracks: Vec<TrackFile>,
    files: BackgroundFiles,
    /// From the library; `None` for the `sing` command.
    listed: Option<LibrarySong>,
}

fn prepare(path: &Path, listed: Option<LibrarySong>) -> Result<Prepared> {
    let bytes =
        std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
    let parsed = match song::parse(&bytes) {
        Ok(parsed) => parsed,
        Err(rejected) => bail!("{} can't be played: {rejected}", path.display()),
    };
    for warning in &parsed.warnings {
        warn!("{}: {}", path.display(), warning.message);
    }
    let song = parsed.song;
    let folder = path.parent().unwrap_or(Path::new("."));
    let tracks = tracks_for_song(folder, &song)?;
    let find = |name: &Option<String>| match name.as_deref().map(|n| find_file(folder, n)) {
        Some(Lookup::Found(path)) => Some(path),
        _ => None,
    };
    let files = BackgroundFiles {
        video: find(&song.video),
        background: find(&song.background),
        cover: find(&song.cover),
    };
    Ok(Prepared {
        hash: identity(&song),
        song,
        tracks,
        files,
        listed,
    })
}

/// Who sang last, without the mics: for "Sing again".
#[derive(Debug, Clone)]
struct Singer {
    slot: usize,
    name: String,
    difficulty: Difficulty,
    part: usize,
}

/// What lasts from one screen to the next.
struct Session {
    theme: Theme,
    /// Who wears the crown (SPEC section 8), until someone else wins.
    crown: Crown,
    origin: Instant,
    records: Records,
    writer: Writer,
    mic_choice: MicChoice,
    /// Difficulty by slot for mics that join during a song.
    difficulties: [Difficulty; 4],
    current: Option<Prepared>,
    singers: Vec<Singer>,
    /// Who sat where, for saving scores. All `None` for `sing`.
    seats: [Option<Seat>; 4],
    /// Mics sitting out, kept open.
    benched: Vec<(usize, Mic)>,
    /// `~/.local/share/karaoke-star/pictures/`, for own profile pictures.
    pictures: Option<PathBuf>,
    /// The beeps of "Test mics", in the cache (never a song folder).
    mic_test_file: Option<PathBuf>,
    /// The last results' guest performances, by player, for "Save to a
    /// profile".
    unsaved: Vec<Option<Performance>>,
    /// `sing`: leave after the results, and no players screen.
    one_song: bool,
    /// As in use now; `saved` as last written to `settings.toml`.
    settings: Settings,
    saved: Settings,
    /// `None`: nothing is saved (no home folder, or the `sing` command).
    settings_path: Option<PathBuf>,
    /// Each audio file's beats and loudness, found when the library was
    /// scanned.
    analyses: HashMap<PathBuf, library::beats::Analysis>,
}

impl Session {
    /// How much to scale the song whose music is `audio`, so it plays as
    /// loud as the others: 1 with "Same loudness" off, or not measured yet.
    fn gain_for(&self, audio: &Path) -> f32 {
        if !self.settings.sound.same_loudness {
            return 1.0;
        }
        audio::loudness::gain(self.analyses.get(audio).and_then(|a| a.loudness))
    }

    fn guest_difficulty(&self) -> Difficulty {
        self.settings.singing.guest_difficulty
    }

    /// The settings for singing the current song.
    fn sing_settings(&self) -> SingSettings {
        let s = &self.settings;
        let offset = self
            .current
            .as_ref()
            .and_then(|p| self.records.lyric_offsets.get(&p.hash))
            .copied()
            .unwrap_or(0);
        SingSettings {
            background: s.video.background,
            dimming: s.video.dimming.unwrap_or(self.theme.defaults.video_dim),
            sparkles: s.look.sparkles,
            cover_colors: s.video.cover_colors,
            large: s.look.large,
            syllables: s
                .look
                .syllables_on_notes
                .unwrap_or(self.theme.defaults.syllables_on_notes),
            scoring: s.singing.scoring,
            speed: s.singing.scroll_speed,
            music: s.sound.music,
            original_singer: s.sound.original_singer,
            lyric_offset_ms: offset,
            can_change_players: !self.one_song,
            mic_delay_s: f64::from(s.mics.delay_ms) / 1000.0,
        }
    }

    /// The singing screen changed settings (pause menu, `V`): keep them,
    /// and this song's lyric timing in the database.
    fn keep_sing_changes(&mut self, changed: SingSettings) {
        let s = &mut self.settings;
        s.video.background = changed.background;
        if changed.dimming != self.theme.defaults.video_dim || s.video.dimming.is_some() {
            s.video.dimming = Some(changed.dimming);
        }
        s.look.sparkles = changed.sparkles;
        s.sound.original_singer = changed.original_singer;
        if let Some(hash) = self.current.as_ref().map(|p| p.hash.clone()) {
            let before = self.records.lyric_offsets.get(&hash).copied().unwrap_or(0);
            if before != changed.lyric_offset_ms {
                self.writer
                    .send(Write::LyricOffset(hash.clone(), changed.lyric_offset_ms));
                if changed.lyric_offset_ms == 0 {
                    self.records.lyric_offsets.remove(&hash);
                } else {
                    self.records
                        .lyric_offsets
                        .insert(hash, changed.lyric_offset_ms);
                }
            }
        }
        self.save_settings();
    }

    /// Writes `settings.toml` on the store thread, if anything changed.
    fn save_settings(&mut self) {
        if self.settings == self.saved {
            return;
        }
        if let Some(path) = &self.settings_path {
            self.writer.send(Write::Settings(
                path.clone(),
                Box::new(self.settings.clone()),
            ));
        }
        self.saved = self.settings.clone();
    }
}

fn theme_for(settings: &Settings) -> Theme {
    match settings.look.theme {
        ThemeName::Clean => Theme::clean(),
        ThemeName::Arcade => Theme::arcade(),
        ThemeName::Jukebox => Theme::jukebox(),
    }
}

/// The preview playing in the song list.
struct Preview {
    audio: PathBuf,
    playback: Playback,
    volume: f32,
}

pub fn run(start: Start) -> Result<()> {
    let paths = Paths::find();
    let (one_song, options) = match start {
        Start::OneSong(path, options) => (Some(prepare(&path, None)?), options),
        Start::Songs => (None, SingOptions::default()),
    };
    let settings = paths
        .as_ref()
        .map(|p| Settings::load(&p.settings))
        .unwrap_or_default();
    strings::set_language(settings.controls.language);
    let theme = theme_for(&settings);
    let family = theme.font.clone();
    let fonts = std::thread::Builder::new()
        .name("font loader".into())
        .spawn(move || Text::load(&family))
        .context("could not start the font loader")?;

    let title = one_song
        .as_ref()
        .map(|p| format!("{} - {}", p.song.artist, p.song.title));
    let mut app = app::open(title.as_deref())?;
    apply_window(&mut app, &settings);
    app.gpu.clear(&app.window, theme.ui.ground)?;
    let audio = app
        .sdl
        .audio()
        .map_err(|e| anyhow!("could not start SDL audio: {e}"))?;
    let mut input = Input::new(&app.sdl);
    input.symbols = settings.controls.symbols.setting();
    input.swap_confirm = settings.controls.swap_ab;
    input.pointing.calibration = settings.controls.calibration();
    // We draw the pointers ourselves (SPEC section 11, Pointing).
    app.sdl.mouse().show_cursor(false);
    let mut pointers_drawn: Vec<Pointer> = Vec::new();
    // Each Wii Remote's scrolling by pointing at a list's edge, by slot.
    let mut edge_scrolls: HashMap<usize, EdgeScroll> = HashMap::new();
    let pointing_clock = Instant::now();
    let mut text = fonts
        .join()
        .map_err(|_| anyhow!("the font loader stopped unexpectedly"))?;
    app.video.text_input().start(&app.window);

    let thumbs = Thumbs::new(paths.as_ref().map(|p| p.cache.clone()));
    let mut covers = Covers::new(thumbs);
    let mut songs = SongsScreen::new(theme.clone(), folder_names(&settings));
    // A different song on the start screen each time the game opens.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64);
    songs.set_seed(nanos);
    let mut library = match &paths {
        Some(paths) if one_song.is_none() => Some(library::start(
            settings.song_folders.clone(),
            paths.database.clone(),
        )),
        Some(_) => None,
        None => {
            warn!("no home folder: nothing can be saved");
            None
        }
    };
    let writer = match &paths {
        Some(paths) if one_song.is_none() => Writer::start(paths.database.clone()),
        _ => Writer::none(),
    };

    let mut session = Session {
        theme: theme.clone(),
        // One clock for every playback, so mics opened once stay in step.
        origin: Instant::now(),
        records: Records::default(),
        writer,
        mic_choice: options.mics.clone(),
        difficulties: options.difficulties,
        current: None,
        singers: Vec::new(),
        seats: [None; 4],
        crown: Crown::default(),
        benched: Vec::new(),
        pictures: paths.as_ref().map(|p| p.pictures.clone()),
        mic_test_file: paths.as_ref().map(|p| p.cache.join("mic-test.wav")),
        unsaved: Vec::new(),
        one_song: one_song.is_some(),
        saved: settings.clone(),
        settings,
        settings_path: paths
            .as_ref()
            .filter(|_| one_song.is_none())
            .map(|p| p.settings.clone()),
        analyses: HashMap::new(),
    };
    // The library loads behind the start screen.
    let mut screen = start_screen(&session);
    if let Some(prepared) = one_song {
        let mics = open_mics(&audio, &session);
        let n = mics.len();
        let setups = mics
            .into_iter()
            .map(|(slot, mic)| SingerSetup {
                slot,
                mic,
                name: strings::player_name(slot),
                difficulty: options.difficulties[slot.min(3)],
                part: default_part(slot, n),
            })
            .collect();
        session.current = Some(prepared);
        screen = start_singing(&audio, &mut session, setups, &mut text)?;
    }

    // Folders picked in the system's window arrive here, from SDL's thread.
    let (picked_folders, picked): (Sender<PathBuf>, Receiver<PathBuf>) = channel();
    // Profiles and scores are read once; a rescan sends them again, older
    // than what this thread holds by then.
    let mut have_records = false;
    // The settings screen's folders when it opened: changed ones rescan.
    let mut folders_when_opened: Vec<PathBuf> = Vec::new();
    let mut preview: Option<Preview> = None;
    let mut effects = EffectsOutput::default();
    // The song read for its notes and beat, and the start screen's song.
    let mut tunes = Tunes::default();
    let mut start_song = StartSong::default();
    // Seconds since the screen changed, for the slide between screens, and
    // which way it slides (1: in from the right, a step on in the flow).
    let mut since_change = f64::MAX;
    let mut slide_from = 1.0f32;
    // The theme's neon frame (if it has one): how far its rainbow has
    // flowed, in seconds, and how bright it is now.
    let mut flow_s = 0.0f64;
    let mut frame_alpha = 0.0f32;
    let mut last_frame = Instant::now();
    let mut redraw = true;
    let mut shot = DevShot::from_env();
    // The last press, for going back to the start screen when idle.
    let mut last_press = Instant::now();
    loop {
        let fading = since_change < f64::from(session.theme.widgets.screen_fade);
        let animating = fading
            || motion::is_gliding()
            || match &screen {
                Showing::Start(_) => true,
                Showing::Songs => {
                    songs.is_animating()
                        || covers.is_loading()
                        || preview
                            .as_ref()
                            .is_some_and(|p| p.volume < preview_volume(&session))
                        // Pulsing to the beat.
                        || preview.is_some()
                }
                Showing::Settings(s) => s.is_animating() || covers.is_loading(),
                // The level bars move, and Start pulses to the beat.
                Showing::Players(p) => p.is_animating() || covers.is_loading() || preview.is_some(),
                Showing::Singing(s) => s.is_animating(),
                Showing::Results(r, _) => r.is_animating() || covers.is_loading(),
                // The camera's view changes all the time.
                Showing::WiiSetup(..) => true,
            };
        let mut events: Vec<Event> = Vec::new();
        if !animating && !redraw && !input.is_holding() && shot.is_none() {
            // Wii Remotes report all the time, not as SDL events.
            let wait = if input.pointing.is_active() {
                POINTER_WAIT
            } else {
                IDLE_WAIT
            };
            events.extend(app.events.wait_event_timeout(wait));
        }
        events.extend(app.events.poll_iter());

        let mut presses: Vec<Press> = Vec::new();
        let mut typed = String::new();
        for event in &events {
            if matches!(event, Event::Quit { .. }) {
                info!("bye");
                session.save_settings();
                return Ok(());
            }
            // F11 switches fullscreen anywhere: a window key, not an action.
            if let Event::KeyDown {
                keycode: Some(Keycode::F11),
                repeat: false,
                ..
            } = event
            {
                session.settings.video.fullscreen = !session.settings.video.fullscreen;
                apply_window(&mut app, &session.settings);
                if let Showing::Settings(screen) = &mut screen {
                    let mut changed = screen.settings().clone();
                    changed.video.fullscreen = session.settings.video.fullscreen;
                    **screen = SettingsScreen::new(
                        session.theme.clone(),
                        changed,
                        facts(&audio, &app, &session, &songs),
                        (songs.selected_cover(), session.pictures.clone()),
                    );
                }
                session.save_settings();
            }
            redraw |= app::needs_redraw(event);
            presses.extend(input.handle(event));
            if let Event::TextInput { text: t, .. } = event {
                typed.push_str(t);
            }
            handle_mic_event(event, &audio, &mut session, &mut screen, &mut text);
        }
        presses.extend(input.repeats());
        if let Some(shot) = &mut shot {
            presses.extend(shot.presses(Instant::now()));
            let (w, h) = app.window.size();
            input.pointing.fake_remote = shot.remote();
            for (x, y, click) in shot.take_mouse() {
                let (x, y) = (x * w as f32, y * h as f32);
                if click {
                    input.pointing.mouse_clicked(x, y);
                } else {
                    input.pointing.mouse_moved(x, y);
                }
            }
            redraw = true;
        }
        // Pointing: a click, or A on a remote pointing at the window,
        // presses what is under it; passing over something only
        // highlights it. Not while singing, nor while a screen slides in.
        let (window_w, window_h) = app.window.size();
        input.pointing.set_window(window_w as f32, window_h as f32);
        let mut pointed = input.pointing.frame();
        let fade = f64::from(session.theme.widgets.screen_fade);
        if !points_at(&screen) {
            pointed.shown.clear();
        } else if since_change >= fade {
            let (pixel_w, pixel_h) = app.window.size_in_pixels();
            let padding = menu_padding(&screen, &session.theme);
            let to_screen = |at| design_point(at, (pixel_w, pixel_h), padding);
            // A remote pointing at a long list's top or bottom edge
            // scrolls it, a row at a time (SPEC section 11, Pointing).
            let area = scroll_area(&screen, &songs);
            let band = session.theme.widgets.edge_scroll_band;
            let now = pointing_clock.elapsed().as_secs_f64();
            edge_scrolls.retain(|slot, _| pointed.shown.iter().any(|p| p.slot == Some(*slot)));
            for pointer in &pointed.shown {
                let Some(slot) = pointer.slot else { continue };
                let scroll = edge_scrolls.entry(slot).or_default();
                let Some(area) = area else {
                    scroll.stop();
                    continue;
                };
                if let Some(step) = scroll.tick(area, to_screen(pointer.at), band, now) {
                    scroll_screen(&mut screen, &mut songs, step > 0);
                    redraw = true;
                }
            }
            // A pointer that moves highlights what it is over, as focus
            // does; only a click acts on it. Not while it scrolls.
            for pointer in &pointed.moved {
                let scrolling = pointer
                    .slot
                    .and_then(|slot| edge_scrolls.get(&slot))
                    .is_some_and(EdgeScroll::is_held);
                if !scrolling {
                    point_screen(&mut screen, &mut songs, to_screen(pointer.at));
                }
            }
            for at in &pointed.clicks {
                let clicked = point_screen(&mut screen, &mut songs, to_screen(*at));
                presses.extend(clicked.into_iter().map(Press::new));
            }
        }
        if pointed.shown != pointers_drawn {
            pointers_drawn = pointed.shown.clone();
            redraw = true;
        }
        redraw |= !pointed.moved.is_empty();
        redraw |= !presses.is_empty() || !typed.is_empty();
        // SPEC section 8: losing the controller used last pauses the song.
        if let Some(name) = input.take_lost()
            && let Showing::Singing(singing) = &mut screen
        {
            singing.pause(Some(strings::controller_lost(&name)));
            redraw = true;
        }
        while let Ok(folder) = picked.try_recv() {
            info!("folder picked: {}", folder.display());
            if let Showing::Settings(screen) = &mut screen {
                screen.add_folder(folder);
            }
            redraw = true;
        }

        if let Some(events) = &library {
            while let Ok(event) = events.try_recv() {
                match event {
                    LibraryEvent::Records(records) if !have_records => {
                        have_records = true;
                        info!(
                            "{} profiles, {} scores",
                            records.profiles.len(),
                            records.performances.len()
                        );
                        session.records = *records;
                        songs.set_bests(session.records.song_bests());
                    }
                    LibraryEvent::Records(_) => {}
                    LibraryEvent::Cached(list) => songs.set_songs(list, false),
                    LibraryEvent::Analysed(found) => session.analyses.extend(found),
                    LibraryEvent::Scanned(list) => {
                        songs.set_songs(list, true);
                        if let Showing::Settings(screen) = &mut screen {
                            screen.set_folder_songs(
                                songs.folder_counts(&screen.settings().song_folders),
                            );
                        }
                    }
                }
                redraw = true;
            }
        }

        let now = Instant::now();
        let dt = (now - last_frame).as_secs_f64();
        last_frame = now;
        let changed_from = std::mem::discriminant(&screen);
        let step_from = flow_step(&screen);
        if !presses.is_empty() {
            last_press = now;
        }
        screen = match screen {
            Showing::Start(mut start) => {
                // A song from the library plays behind it, with its notes.
                let allowed = session.settings.sound.preview && !session.one_song;
                let finished = preview.as_ref().is_some_and(|p| p.playback.is_finished());
                start_song.pick(allowed, finished, &mut songs);
                let wanted =
                    (start_song.song.as_ref()).and_then(|s| Some((s.audio.clone()?, s.preview_s)));
                let asked = wanted.is_some();
                update_preview(&mut preview, wanted, &audio, &session, dt as f32);
                if asked && preview.is_none() {
                    start_song.failed();
                }
                let song = start_song.song.as_ref();
                start.set_song(song.map(|s| NowPlaying {
                    title: s.title.clone(),
                    artist: s.artist.clone(),
                    cover: s.cover.clone(),
                }));
                if let Some(tune) = tunes.want(song.map(|s| s.path.as_path()))
                    && start.needs_tune()
                {
                    start.set_tune(tune.clone());
                }
                if let Some(p) = &mut preview {
                    let position = p.playback.position_s();
                    let beat = beat_now(p, position, &session.analyses);
                    start.set_position(position, beat);
                }
                match start.update(&presses, input.is_down(Action::Back), dt) {
                    StartNext::Stay => Showing::Start(start),
                    StartNext::Continue => {
                        last_press = now;
                        // The song list opens on the song playing, which
                        // plays on.
                        if let Some(song) = start_song.take() {
                            songs.select_playing(song.path);
                        }
                        Showing::Songs
                    }
                    StartNext::Quit => break,
                }
            }
            // SPEC section 8: after 5 idle minutes, back to the start.
            Showing::Songs if now - last_press >= BACK_TO_START_AFTER => {
                preview = None;
                start_screen(&session)
            }
            Showing::Songs => match songs.update(&presses, &typed, dt) {
                SongsNext::Stay => {
                    let wanted = songs.preview().filter(|_| session.settings.sound.preview);
                    update_preview(&mut preview, wanted, &audio, &session, dt as f32);
                    // Sing swells on the preview's beat.
                    songs.set_beat(preview_beat(&mut preview, &session));
                    // The selected record turns while its preview plays,
                    // or always with previews off; never with sparkles off.
                    let sound = &session.settings.sound;
                    let playing = preview.as_ref().is_some_and(|p| !p.playback.is_finished());
                    let still = session.settings.look.sparkles == SparkleLevel::Off;
                    songs.set_turning(!still && (!sound.preview || playing));
                    Showing::Songs
                }
                SongsNext::Quit if session.one_song => break,
                SongsNext::Quit => {
                    preview = None;
                    start_screen(&session)
                }
                // The music plays on in the settings.
                SongsNext::Settings => {
                    folders_when_opened = session.settings.song_folders.clone();
                    Showing::Settings(Box::new(SettingsScreen::new(
                        session.theme.clone(),
                        session.settings.clone(),
                        facts(&audio, &app, &session, &songs),
                        (songs.selected_cover(), session.pictures.clone()),
                    )))
                }
                // The preview plays on while the singers are picked.
                SongsNext::Sing(song) => {
                    let path = song.path.clone();
                    match prepare(&path, Some(*song)) {
                        Ok(prepared) => {
                            session.current = Some(prepared);
                            let mics = open_mics(&audio, &session);
                            players_screen(&session, mics)
                        }
                        // Rule 5: a broken song is reported and the list stays.
                        Err(error) => {
                            warn!("{error:#}");
                            Showing::Songs
                        }
                    }
                }
            },
            Showing::Settings(mut settings) => {
                let from_keyboard = matches!(input.last_device(), Device::Keyboard);
                let next = settings.update(
                    &presses,
                    (&typed, from_keyboard),
                    &mut session.records,
                    &session.writer,
                );
                // The selected song plays on, except while the mics are
                // tested: they would hear it.
                let music = songs
                    .selected_preview()
                    .filter(|_| session.settings.sound.preview && !settings.is_testing());
                update_preview(&mut preview, music, &audio, &session, dt as f32);
                let wanted = settings.settings().clone();
                apply_settings(
                    &mut session,
                    &wanted,
                    (&mut app, &mut input),
                    (&mut songs, &mut settings),
                );
                match settings.mic_request() {
                    Some(true) => {
                        settings.set_mics(Vec::new());
                        settings.set_mics(open_all_mics(&audio, &session));
                    }
                    Some(false) => settings.set_mics(Vec::new()),
                    None => {}
                }
                let rescan = |session: &Session, songs: &mut SongsScreen| {
                    songs.set_folders(folder_names(&session.settings));
                    songs.set_loading();
                    paths.as_ref().map(|paths| {
                        library::start(
                            session.settings.song_folders.clone(),
                            paths.database.clone(),
                        )
                    })
                };
                match next {
                    SettingsNext::Stay => Showing::Settings(settings),
                    SettingsNext::OpenPictures => {
                        if let Some(folder) = &session.pictures {
                            open_folder(folder.clone());
                        }
                        Showing::Settings(settings)
                    }
                    SettingsNext::Close => {
                        // Names and pictures may have changed.
                        songs.set_bests(session.records.song_bests());
                        session.save_settings();
                        if session.settings.song_folders != folders_when_opened {
                            library = rescan(&session, &mut songs);
                        }
                        Showing::Songs
                    }
                    SettingsNext::Rescan => {
                        session.save_settings();
                        folders_when_opened = session.settings.song_folders.clone();
                        library = rescan(&session, &mut songs);
                        Showing::Settings(settings)
                    }
                    SettingsNext::PlayMicTest => {
                        let track = settings.mic_test_file().map(|path| audio::TrackFile {
                            path: path.to_path_buf(),
                            role: audio::Role::Music,
                        });
                        let played = track.map(|track| {
                            Playback::start_on(
                                &audio,
                                &[track],
                                (0.0, None),
                                0.0,
                                session.origin,
                                session.settings.sound.output.as_deref(),
                            )
                        });
                        match played {
                            Some(Ok(playback)) => settings.start_mic_test(playback),
                            Some(Err(error)) => {
                                warn!("mic test: {error:#}");
                                settings.mic_test_failed();
                            }
                            None => settings.mic_test_failed(),
                        }
                        Showing::Settings(settings)
                    }
                    SettingsNext::WiiSetup => {
                        Showing::WiiSetup(Box::new(WiiSetup::new(session.theme.clone())), settings)
                    }
                    SettingsNext::PickFolder => {
                        pick_folder(&app, &session.settings, picked_folders.clone());
                        Showing::Settings(settings)
                    }
                }
            }
            Showing::Players(mut players) => {
                let music = songs
                    .selected_preview()
                    .filter(|_| session.settings.sound.preview);
                update_preview(&mut preview, music, &audio, &session, dt as f32);
                // Start swells on the preview's beat.
                players.set_beat(preview_beat(&mut preview, &session));
                let from_keyboard = matches!(input.last_device(), Device::Keyboard);
                match players.update(
                    &presses,
                    &typed,
                    from_keyboard,
                    &mut session.records,
                    &session.writer,
                ) {
                    PlayersNext::Stay => Showing::Players(players),
                    // The mics close with the screen.
                    PlayersNext::Back => Showing::Songs,
                    PlayersNext::Start => {
                        preview = None;
                        let lineup = players.into_lineup(&mut session.records, &session.writer);
                        session.seats = lineup.seats;
                        session.benched = lineup.benched;
                        match start_singing(&audio, &mut session, lineup.singers, &mut text) {
                            Ok(next) => next,
                            Err(error) => {
                                warn!("{error:#}");
                                session.benched.clear();
                                Showing::Songs
                            }
                        }
                    }
                }
            }
            Showing::Singing(mut singing) => {
                let next = singing.update(&presses, dt);
                if let Some(changed) = singing.take_changes() {
                    session.keep_sing_changes(changed);
                }
                match next {
                    Next::Stay => Showing::Singing(singing),
                    Next::Quit if session.one_song => break,
                    // Aborted: nothing is saved (SPEC section 10).
                    Next::Quit => {
                        session.benched.clear();
                        Showing::Songs
                    }
                    Next::Restart => {
                        let mics = singing.into_mics();
                        let (setups, mut benched) = sing_again(&session.singers, mics);
                        session.benched.append(&mut benched);
                        start_singing(&audio, &mut session, setups, &mut text)?
                    }
                    Next::ChangePlayers => {
                        let mut mics = singing.into_mics();
                        mics.append(&mut session.benched);
                        mics.sort_by_key(|(slot, _)| *slot);
                        players_screen(&session, mics)
                    }
                    Next::Results => {
                        let results = singing.results();
                        let mut mics = singing.into_mics();
                        mics.append(&mut session.benched);
                        let shown = finish_song(&mut session, results, &mut text);
                        songs.set_bests(session.records.song_bests());
                        Showing::Results(Box::new(shown), mics)
                    }
                }
            }
            Showing::WiiSetup(mut setup, mut settings) => {
                setup.set_views(input.pointing.remote_views());
                match setup.update(&presses) {
                    SetupNext::Stay => Showing::WiiSetup(setup, settings),
                    SetupNext::Set(calibration) => {
                        input.pointing.calibration = calibration;
                        let saved = settings::PointerSetup::from_calibration(calibration);
                        session.settings.controls.pointer = Some(saved);
                        settings.set_pointer(saved);
                        session.save_settings();
                        Showing::WiiSetup(setup, settings)
                    }
                    SetupNext::Leave => Showing::Settings(settings),
                }
            }
            Showing::Results(mut results, mics) => {
                // The song just sung plays on, from its preview.
                let music = (session.current.as_ref())
                    .and_then(|p| p.listed.as_ref())
                    .and_then(|song| Some((song.audio.clone()?, song.preview_s)))
                    .filter(|_| session.settings.sound.preview);
                update_preview(&mut preview, music, &audio, &session, dt as f32);
                let from_keyboard = matches!(input.last_device(), Device::Keyboard);
                let next = results.update(&presses, (&typed, from_keyboard), dt);
                if let Some(save) = results.take_save() {
                    save_guest(&mut session, &mut results, save, &mut text);
                    songs.set_bests(session.records.song_bests());
                }
                match next {
                    ResultsNext::Stay => Showing::Results(results, mics),
                    ResultsNext::NextSong if session.one_song => break,
                    // The mics close; the next song opens them again.
                    ResultsNext::NextSong => Showing::Songs,
                    ResultsNext::ChangePlayers => players_screen(&session, mics),
                    ResultsNext::SingAgain => {
                        preview = None;
                        let (setups, benched) = sing_again(&session.singers, mics);
                        session.benched = benched;
                        start_singing(&audio, &mut session, setups, &mut text)?
                    }
                }
            }
        };
        // The beat analysis rests while a song is sung.
        let singing = matches!(screen, Showing::Singing(_));
        library::beats::RESTING.store(singing, std::sync::atomic::Ordering::Relaxed);
        if std::mem::discriminant(&screen) != changed_from {
            redraw = true;
            since_change = 0.0;
            slide_from = if flow_step(&screen) >= step_from {
                1.0
            } else {
                -1.0
            };
        } else {
            since_change += dt.min(0.1);
        }
        // The rainbow flows, at half speed for "subtle" sparkles and not at
        // all for "off". The frame fades to how bright this screen wants it.
        let still = session.settings.look.sparkles == SparkleLevel::Off;
        flow_s += dt.min(0.1)
            * match session.settings.look.sparkles {
                SparkleLevel::Full => 1.0,
                SparkleLevel::Subtle => 0.5,
                SparkleLevel::Off => 0.0,
            };
        let frame_target = match (&screen, &session.theme.frame) {
            (_, None) | (Showing::Start(_) | Showing::WiiSetup(..), _) => 0.0,
            (Showing::Singing(s), Some(f)) if s.golden_hit() => f.singing_golden,
            (Showing::Singing(_), Some(f)) => f.singing_idle,
            _ => 1.0,
        };
        let frame_fading = (frame_alpha - frame_target).abs() > 1e-3;
        if frame_fading {
            let fade_s = session
                .theme
                .frame
                .as_ref()
                .map_or(0.25, |f| f.singing_fade);
            let step =
                (dt.min(0.1) as f32 / fade_s.max(0.01)) * (frame_target - frame_alpha).signum();
            frame_alpha = if (frame_target - frame_alpha).abs() <= step.abs() {
                frame_target
            } else {
                frame_alpha + step
            };
        }

        // Sound effects: the screen's own, else the presses'. None while a
        // song plays (the mics would hear them) or the mics are tested.
        let quiet = match &screen {
            Showing::Singing(s) => !s.menu_open(),
            Showing::Settings(s) => s.is_testing(),
            Showing::WiiSetup(..) => false,
            _ => false,
        };
        let mut cues = sound::take();
        if cues.is_empty() && !quiet {
            cues.extend(sound::for_presses(&presses));
        }
        effects.play(&audio, &session.settings, &cues);

        let fade = f64::from(session.theme.widgets.screen_fade);
        let animating = since_change < fade
            || motion::is_gliding()
            || frame_fading
            || (frame_alpha > 0.0 && !still)
            || match &screen {
                Showing::Start(_) => true,
                Showing::Songs => songs.is_animating() || covers.is_loading() || preview.is_some(),
                Showing::Settings(s) => s.is_animating() || covers.is_loading(),
                // The level bars move, and Start pulses to the beat.
                Showing::Players(p) => p.is_animating() || covers.is_loading() || preview.is_some(),
                Showing::Singing(s) => s.is_animating(),
                Showing::Results(r, _) => r.is_animating() || covers.is_loading(),
                // The camera's view changes all the time.
                Showing::WiiSetup(..) => true,
            };
        if redraw || animating {
            let (width, height) = app.window.size_in_pixels();
            let mut list = DrawList::new(width, height, Rgba::TRANSPARENT);
            text.begin_frame();
            covers.begin_frame();
            let symbols = input.symbols();
            motion::begin_frame(dt, since_change == 0.0);
            neon::set_flow(neon::flow(&session.theme, flow_s));
            // Menus sit inside the neon frame: drawn smaller, then moved in.
            let padding = menu_padding(&screen, &session.theme);
            let [pad_top, pad_right, pad_bottom, pad_left] = padding;
            let full = (list.width, list.height);
            list.width -= pad_left + pad_right;
            list.height -= pad_top + pad_bottom;
            match &mut screen {
                Showing::Start(s) => s.draw(&mut list, &mut text, symbols, &mut covers),
                Showing::Songs => songs.draw(&mut list, &mut text, symbols, &mut covers),
                Showing::Settings(s) => s.draw(&mut list, &mut text, symbols, &mut covers),
                Showing::Players(p) => {
                    p.draw(&mut list, &mut text, symbols, &mut covers, &session.records)
                }
                Showing::Singing(s) => s.draw(&mut list, &mut text, symbols, &mut covers),
                Showing::Results(r, _) => r.draw(&mut list, &mut text, symbols, &mut covers),
                Showing::WiiSetup(s, _) => s.draw(&mut list, &mut text, symbols),
            }
            (list.width, list.height) = full;
            if padding != [0.0; 4] {
                list.shift_since(0, (pad_left, pad_top), 1.0);
            }
            // A new screen slides in from the side and fades up out of the
            // ground colour.
            if since_change < fade {
                let amount = motion::ease_out((since_change / fade) as f32);
                list.clear = session.theme.ui.ground;
                let slide = slide_from * session.theme.widgets.screen_slide;
                motion::arrive(&mut list, 0, amount, (slide, 0.0));
            }
            // Over everything, and still while screens slide.
            if let Some(frame) = &session.theme.frame
                && frame_alpha > 0.0
            {
                let flow = neon::flow(&session.theme, flow_s);
                neon::draw_frame(&mut list, &session.theme, frame, flow, frame_alpha);
            }
            for pointer in &pointers_drawn {
                draw_pointer(&mut list, &session.theme, pointer);
            }
            if let Some(shot) = &shot
                && shot.ready(Instant::now())
            {
                let (w, h, rgb) = app.gpu.capture(&app.window, &list, text.take_uploads())?;
                shot.save(w, h, &rgb)?;
                info!("screenshot saved");
                break;
            }
            app.gpu.render(&app.window, &list, text.take_uploads())?;
            // A full glyph atlas leaves gaps: draw again next frame.
            redraw = list.is_incomplete();
        }
    }
    session.save_settings();
    info!("bye");
    Ok(())
}

/// Screens that can be pointed at: menus, and the pause menu over a song.
fn points_at(screen: &Showing) -> bool {
    match screen {
        Showing::Singing(s) => s.menu_open(),
        _ => true,
    }
}

/// A pointer's place, as a fraction of the window, in the screen's own
/// units: menus sit inside the neon frame's padding.
fn design_point(
    (fx, fy): (f32, f32),
    (pixel_w, pixel_h): (u32, u32),
    [top, _, _, left]: [f32; 4],
) -> (f32, f32) {
    let list = DrawList::new(pixel_w, pixel_h, Rgba::TRANSPARENT);
    (fx * list.width - left, fy * list.height - top)
}

/// The neon frame's padding around a screen: top, right, bottom, left.
fn menu_padding(screen: &Showing, theme: &Theme) -> [f32; 4] {
    match screen {
        Showing::Songs | Showing::Settings(_) | Showing::Players(_) | Showing::Results(..) => {
            neon::menu_padding(theme)
        }
        // The setup's targets are at fractions of the whole window.
        Showing::Start(_) | Showing::Singing(_) | Showing::WiiSetup(..) => [0.0; 4],
    }
}

/// Tells the screen showing where a pointer is. Returns what a click there
/// presses.
/// The long list on `screen` that pointing at its edges scrolls, in its
/// design units.
fn scroll_area(screen: &Showing, songs: &SongsScreen) -> Option<Rect> {
    match screen {
        Showing::Songs => songs.scroll_area(),
        Showing::Settings(s) => s.scroll_area(),
        _ => None,
    }
}

fn scroll_screen(screen: &mut Showing, songs: &mut SongsScreen, down: bool) {
    match screen {
        Showing::Songs => songs.scroll_step(down),
        Showing::Settings(s) => s.scroll_step(down),
        _ => {}
    }
}

fn point_screen(screen: &mut Showing, songs: &mut SongsScreen, at: (f32, f32)) -> Vec<Action> {
    match screen {
        Showing::Settings(s) => s.point(at),
        Showing::Songs => songs.point(at),
        Showing::Start(s) => s.point(at),
        Showing::Players(p) => p.point(at),
        Showing::Singing(s) => s.point(at),
        Showing::Results(r, _) => r.point(at),
        Showing::WiiSetup(s, _) => s.point(at),
    }
}

/// An arrow with its tip at the pointer: a Wii Remote's in its player's
/// colour (rule 8), the mouse's in the theme's text colour.
fn draw_pointer(list: &mut DrawList, theme: &Theme, pointer: &Pointer) {
    let w = &theme.widgets;
    let color = match pointer.slot {
        Some(slot) => theme.players.colors[slot % 4],
        None => theme.ui.text,
    };
    let (x, y) = (pointer.at.0 * list.width, pointer.at.1 * list.height);
    let size = w.pointer_size;
    // A slim rounded triangle on a dark edge, its tip at the point and
    // its middle leaning right of straight down, like an arrow's head.
    let (r, edge) = (w.pointer_radius, w.pointer_edge_width);
    let (lean_sin, lean_cos) = 0.45_f32.sin_cos();
    let half_base = size * 0.28;
    let base = (x + lean_sin * size, y + lean_cos * size);
    let corners = [
        (x, y),
        (base.0 - lean_cos * half_base, base.1 + lean_sin * half_base),
        (base.0 + lean_cos * half_base, base.1 - lean_sin * half_base),
    ];
    list.rounded_triangle(corners, r, edge, w.pointer_edge);
    list.rounded_triangle(corners, r, 0.0, color);
}

fn folder_names(settings: &Settings) -> String {
    settings
        .song_folders
        .iter()
        .map(|f| f.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The preview's volume from the settings, 0 to 1.
fn preview_volume(session: &Session) -> f32 {
    volume(session.settings.sound.preview_volume)
}

/// What the settings screen lists: monitors, sound outputs, songs found.
fn facts(
    audio: &sdl3::AudioSubsystem,
    app: &app::App,
    session: &Session,
    songs: &SongsScreen,
) -> Facts {
    let monitors = match app.video.displays() {
        Ok(displays) => displays.iter().filter_map(|d| d.get_name().ok()).collect(),
        Err(error) => {
            warn!("could not list monitors: {error}");
            Vec::new()
        }
    };
    Facts {
        monitors,
        outputs: audio::output_names(audio),
        folder_songs: songs.folder_counts(&session.settings.song_folders),
        theme_dimming: session.theme.defaults.video_dim,
        theme_syllables: session.theme.defaults.syllables_on_notes,
        mics: Vec::new(),
        mic_test_file: session.mic_test_file.clone(),
        mic_reports: Default::default(),
        mic_testing: None,
        mic_test_failed: false,
        people: crate::screens::settings::people(&session.records),
        person: 0,
        pictures: Vec::new(),
    }
}

/// Shows a folder in the system's file browser, made first if missing.
/// On a worker thread: the browser may take a moment (rule 4).
fn open_folder(folder: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("open folder".into())
        .spawn(move || {
            if let Err(error) = std::fs::create_dir_all(&folder) {
                warn!("could not make {}: {error}", folder.display());
            }
            let browser = if cfg!(windows) {
                "explorer"
            } else {
                "xdg-open"
            };
            match std::process::Command::new(browser).arg(&folder).status() {
                // Explorer reports failure even when it opens the folder.
                Ok(status) if status.success() || cfg!(windows) => {}
                Ok(status) => warn!("{browser} {}: {status}", folder.display()),
                Err(error) => warn!("could not run {browser}: {error}"),
            }
        });
    if let Err(error) = spawned {
        warn!("could not open the folder: {error}");
    }
}

/// Applies what the settings screen changed, at once.
fn start_screen(session: &Session) -> Showing {
    let mut start = StartScreen::new(session.theme.clone());
    start.set_sparkles(session.settings.look.sparkles);
    Showing::Start(Box::new(start))
}

fn apply_settings(
    session: &mut Session,
    new: &Settings,
    (app, input): (&mut app::App, &mut Input),
    (songs, screen): (&mut SongsScreen, &mut SettingsScreen),
) {
    if *new == session.settings {
        return;
    }
    let old = std::mem::replace(&mut session.settings, new.clone());
    let new_language = old.controls.language != new.controls.language;
    if new_language {
        info!("language: {:?}", new.controls.language);
        strings::set_language(new.controls.language);
    }
    if old.look.theme != new.look.theme || new_language {
        info!("theme: {:?}", new.look.theme);
        session.theme = theme_for(new);
        // Laid out again: in the new look, or in the new language.
        songs.set_theme(session.theme.clone());
        screen.set_theme(session.theme.clone());
    }
    if old.controls != new.controls {
        input.symbols = new.controls.symbols.setting();
        input.swap_confirm = new.controls.swap_ab;
        input.pointing.calibration = new.controls.calibration();
    }
    if old.video.fullscreen != new.video.fullscreen || old.video.monitor != new.video.monitor {
        apply_window(app, new);
    }
}

/// Fullscreen on or off, on the chosen monitor. Rule 5: what can't be done
/// is logged.
fn apply_window(app: &mut app::App, settings: &Settings) {
    let video = &settings.video;
    let display = video.monitor.as_ref().and_then(|name| {
        let displays = app.video.displays().ok()?;
        let found = displays
            .into_iter()
            .find(|d| d.get_name().is_ok_and(|n| n == *name));
        if found.is_none() {
            info!("the monitor {name} is not there");
        }
        found
    });
    if video.fullscreen {
        // A display's own desktop mode puts the window on that display.
        let mode = display.and_then(|d| d.get_mode().ok());
        if let Err(error) = app.window.set_display_mode(mode) {
            warn!("could not choose the monitor: {error}");
        }
        if let Err(error) = app.window.set_fullscreen(true) {
            warn!("could not go fullscreen: {error}");
        }
    } else {
        if let Err(error) = app.window.set_fullscreen(false) {
            warn!("could not leave fullscreen: {error}");
        }
        // Wayland lets the desktop place windows: this works on X11 only.
        if let Some(bounds) = display.and_then(|d| d.get_bounds().ok()) {
            let (w, h) = app.window.size();
            let x = bounds.x() + (bounds.width() as i32 - w as i32) / 2;
            let y = bounds.y() + (bounds.height() as i32 - h as i32) / 2;
            app.window.set_position(x.into(), y.into());
        }
    }
}

/// Opens the system's folder window. Its answer comes later, on another
/// thread, through `sender`; cancelling sends nothing.
fn pick_folder(app: &app::App, settings: &Settings, sender: Sender<PathBuf>) {
    // SDL refuses a start folder that isn't UTF-8, by panicking: leave
    // those out.
    let start = settings
        .song_folders
        .first()
        .filter(|f| f.to_str().is_some() && f.is_dir())
        .cloned();
    sdl3::dialog::show_open_folder_dialog(
        start,
        false,
        &app.window,
        Box::new(move |result, _| match result {
            Ok(folders) => {
                for folder in folders {
                    let _ = sender.send(folder);
                }
            }
            Err(error) => info!("no folder picked: {error:?}"),
        }),
    );
}

/// The players screen for the current song. Only songs from the list have
/// one; without, back to the list.
fn players_screen(session: &Session, mics: Vec<(usize, Mic)>) -> Showing {
    match session.current.as_ref().and_then(|p| p.listed.clone()) {
        Some(song) => {
            let mut screen = PlayersScreen::new(
                session.theme.clone(),
                song,
                mics,
                &session.records,
                session.guest_difficulty(),
            );
            screen.set_crown(session.crown.clone());
            if let Some(prepared) = &session.current {
                let names = prepared
                    .song
                    .voices
                    .iter()
                    .map(|v| v.name.clone())
                    .collect();
                screen.set_part_names(names);
            }
            Showing::Players(Box::new(screen))
        }
        None => Showing::Songs,
    }
}

/// The mics found, as the system lists them, and the player each sings as
/// (Settings › Microphones): `None` when off or left over. With `sing
/// --mics`, the order given.
fn placed_mics(audio: &sdl3::AudioSubsystem, session: &Session) -> Vec<(Option<usize>, MicInfo)> {
    let found = chosen(&mic::list(audio), &session.mic_choice);
    let slots: Vec<Option<usize>> = match session.mic_choice {
        MicChoice::All => {
            let names: Vec<&str> = found.iter().map(|m| m.name.as_str()).collect();
            session.settings.mics.players(&names)
        }
        MicChoice::Numbers(_) => (0..found.len()).map(|i| (i < 4).then_some(i)).collect(),
    };
    slots.into_iter().zip(found).collect()
}

/// Opens the mics to sing with, in their players' slots (rule 5: one that
/// won't open is reported). Mics that are off stay closed.
fn open_mics(audio: &sdl3::AudioSubsystem, session: &Session) -> Vec<(usize, Mic)> {
    let mut mics = Vec::new();
    let mut placed = placed_mics(audio, session);
    placed.sort_by_key(|(slot, _)| slot.unwrap_or(usize::MAX));
    for (slot, info) in placed {
        let Some(slot) = slot else {
            info!("not used: {}", info.name);
            continue;
        };
        match open_mic(audio, &info, session) {
            Ok(opened) => {
                info!("P{}: {}", slot + 1, info.name);
                mics.push((slot, opened));
            }
            Err(error) => warn!("{error:#}"),
        }
    }
    if mics.is_empty() {
        info!("no microphones: notes and lyrics only");
    }
    mics
}

/// Every mic for Settings › Microphones, off ones too, so they can be
/// turned on and their levels show which is which.
fn open_all_mics(audio: &sdl3::AudioSubsystem, session: &Session) -> Vec<(Option<usize>, Mic)> {
    let mut mics = Vec::new();
    for (slot, info) in placed_mics(audio, session) {
        match open_mic(audio, &info, session) {
            Ok(opened) => mics.push((slot, opened)),
            Err(error) => warn!("{error:#}"),
        }
    }
    mics
}

/// Opens a mic at its own sensitivity (Settings › Microphones).
fn open_mic(audio: &sdl3::AudioSubsystem, info: &MicInfo, session: &Session) -> Result<Mic> {
    let opened = Mic::open(audio, info, session.origin)?;
    let sensitivity = session.settings.mics.sensitivity_of(&info.name);
    opened.set_min_level(settings::min_level(sensitivity));
    Ok(opened)
}

/// "Sing again": the same singers on the same mics. Mics without a singer
/// (sitting out, or new) sit out again.
fn sing_again(
    singers: &[Singer],
    mics: Vec<(usize, Mic)>,
) -> (Vec<SingerSetup>, Vec<(usize, Mic)>) {
    let mut setups = Vec::new();
    let mut benched = Vec::new();
    for (slot, mic) in mics {
        match singers.iter().find(|s| s.slot == slot) {
            Some(s) => setups.push(SingerSetup {
                slot,
                mic,
                name: s.name.clone(),
                difficulty: s.difficulty,
                part: s.part,
            }),
            None => benched.push((slot, mic)),
        }
    }
    (setups, benched)
}

/// Starts the current song with these singers.
fn start_singing(
    audio: &sdl3::AudioSubsystem,
    session: &mut Session,
    setups: Vec<SingerSetup>,
    text: &mut Text,
) -> Result<Showing> {
    let prepared = session
        .current
        .as_ref()
        .ok_or_else(|| anyhow!("no song to sing"))?;
    let song = &prepared.song;
    let start_s = song.start_s.unwrap_or(0.0);
    // Songs that start singing at once get a moment of silence first.
    let lead_s = crate::song::timing::lead_in_s(song, start_s);
    let playback = Playback::start_on(
        audio,
        &prepared.tracks,
        (start_s, song.end_s),
        lead_s,
        session.origin,
        session.settings.sound.output.as_deref(),
    )?;
    // The analysis is of the music track: the instrumental, if separate.
    if let Some(music) = prepared.tracks.iter().find(|t| t.role == Role::Music) {
        playback.set_gain(session.gain_for(&music.path));
    }
    session.singers = setups
        .iter()
        .map(|s| Singer {
            slot: s.slot,
            name: s.name.clone(),
            difficulty: s.difficulty,
            part: s.part,
        })
        .collect();
    info!("singing {} - {}", song.artist, song.title);
    let crowned: Vec<usize> = setups
        .iter()
        .map(|s| s.slot)
        .filter(|&slot| {
            session
                .seats
                .get(slot)
                .copied()
                .flatten()
                .is_some_and(|seat| session.crown.wears(slot, seat))
        })
        .collect();
    let mut screen = SingScreen::new(
        session.theme.clone(),
        song.clone(),
        playback,
        prepared.files.clone(),
        (setups, session.difficulties),
        session.sing_settings(),
        text,
    );
    screen.set_crowned(&crowned);
    screen.set_mic_delays(&session.settings.mics.delay);
    Ok(Showing::Singing(Box::new(screen)))
}

/// The song is over: compares with the saved scores, saves the new ones
/// (before the results appear, SPEC section 10) and makes the results
/// screen.
fn finish_song(session: &mut Session, mut results: Results, text: &mut Text) -> ResultsScreen {
    let hash = session
        .current
        .as_ref()
        .map(|p| p.hash.clone())
        .unwrap_or_default();
    let scoring = session.settings.singing.scoring;
    // Scoring off: nothing is judged or saved (SPEC section 8).
    let judged = if scoring {
        judge(
            &session.records,
            &results,
            &session.seats,
            &hash,
            writer::now(),
        )
    } else {
        Judged {
            improved: vec![None; results.players.len()],
            personal_best: vec![false; results.players.len()],
            song_record: false,
            performances: Vec::new(),
            guests: vec![None; results.players.len()],
        }
    };
    if scoring {
        results.pick_highlights(&judged.improved);
    }
    for p in &results.players {
        info!("P{}: {} points", p.slot + 1, p.outcome.total);
    }
    session.unsaved = judged.guests.clone();
    for performance in judged.performances {
        session.writer.send(Write::Performance(performance.clone()));
        session.records.performances.push(performance);
    }
    let players = results
        .players
        .iter()
        .zip(&judged.personal_best)
        .zip(&judged.guests)
        .map(|((p, &personal_best), guest)| {
            let seat = session.seats.get(p.slot).copied().flatten();
            let name = session
                .singers
                .iter()
                .find(|s| s.slot == p.slot)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            let picture = match seat {
                Some(Seat::Profile(id)) => {
                    session.records.profile(id).map(|x| Picture::of(&x.avatar))
                }
                Some(Seat::Guest | Seat::Out) => Some(Picture::Guest),
                None => None,
            };
            PlayerInfo {
                name,
                picture,
                personal_best,
                can_save: guest.is_some(),
            }
        })
        .collect();
    let info = ResultsInfo {
        players,
        song_record: judged.song_record,
        can_change_players: !session.one_song,
        scoring_off: !scoring,
    };
    let screen = ResultsScreen::new(session.theme.clone(), results, info, text);
    // The `sing` command has no profiles, so no crown to carry.
    if !session.one_song {
        let winners = screen
            .winner_slots()
            .into_iter()
            .filter_map(|slot| Some((slot, session.seats.get(slot).copied().flatten()?)))
            .collect();
        session.crown.won(winners);
    }
    screen
}

/// "Save to a profile": a new profile with the guest's score. It sits in
/// the guest's place from now on, so "Sing again" sings as it.
fn save_guest(
    session: &mut Session,
    results: &mut ResultsScreen,
    save: crate::screens::results::SaveGuest,
    text: &mut Text,
) {
    if let Some(problem) = session.records.name_problem(&save.name) {
        results.name_problem(problem);
        return;
    }
    let Some(mut performance) = session.unsaved.get_mut(save.player).and_then(Option::take) else {
        return;
    };
    let profile = session
        .records
        .new_profile(&save.name, crate::avatars::COUNT);
    performance.profile_id = profile.id;
    info!(
        "saved a guest's {} points as {}",
        performance.score, profile.name
    );
    session.writer.send(Write::Profile(profile.clone()));
    session.writer.send(Write::Performance(performance.clone()));
    if let Some(singer) = session.singers.iter_mut().find(|s| s.slot == save.slot) {
        singer.name = profile.name.clone();
    }
    if let Some(seat) = session.seats.get_mut(save.slot) {
        *seat = Some(Seat::Profile(profile.id));
    }
    session.crown.saved(save.slot, profile.id);
    session.records.performances.push(performance);
    session.records.profiles.push(profile.clone());
    results.saved(
        save.player,
        &profile.name,
        Picture::of(&profile.avatar),
        text,
    );
}

/// What a finished song means, from the records before it.
#[derive(Debug, PartialEq)]
struct Judged {
    /// By player, in the order of `Results::players`.
    improved: Vec<Option<u32>>,
    personal_best: Vec<bool>,
    song_record: bool,
    /// To save: profiles' performances with points.
    performances: Vec<Performance>,
    /// Guests' performances with points, by player: "Save to a profile"
    /// gives them a profile id.
    guests: Vec<Option<Performance>>,
}

fn judge(
    records: &Records,
    results: &Results,
    seats: &[Option<Seat>; 4],
    song_hash: &str,
    now: i64,
) -> Judged {
    let players = results.players.len();
    let mut judged = Judged {
        improved: vec![None; players],
        personal_best: vec![false; players],
        song_record: false,
        performances: Vec::new(),
        guests: vec![None; players],
    };
    let mut records_set: HashMap<usize, bool> = HashMap::new();
    for (i, p) in results.players.iter().enumerate() {
        let seat = seats.get(p.slot).copied().flatten();
        // A silent mic isn't a performance: 0 points are not saved.
        if p.outcome.total == 0 || song_hash.is_empty() {
            continue;
        }
        let id = match seat {
            Some(Seat::Profile(id)) => id,
            Some(Seat::Guest) => 0,
            _ => continue,
        };
        let performance = Performance {
            profile_id: id,
            song_hash: song_hash.to_owned(),
            score: p.outcome.total,
            difficulty: p.difficulty,
            voice: p.voice,
            players,
            outcome: p.outcome,
            sung_at: now,
        };
        if seat == Some(Seat::Guest) {
            judged.guests[i] = Some(performance);
            continue;
        }
        let news = records::news(records, &performance);
        judged.improved[i] = news.improved_by;
        judged.personal_best[i] = news.personal_best;
        records_set.insert(i, news.song_record);
        judged.performances.push(performance);
    }
    judged.song_record = records_set.values().any(|r| *r);
    judged
}

/// Mics plugged in or out on the players screen, while singing or on the
/// results.
fn handle_mic_event(
    event: &Event,
    audio: &sdl3::AudioSubsystem,
    session: &mut Session,
    screen: &mut Showing,
    text: &mut Text,
) {
    let has_mic = |screen: &Showing, id: u32| match screen {
        Showing::Start(_) | Showing::Songs | Showing::Settings(_) | Showing::WiiSetup(..) => true,
        Showing::Players(p) => p.has_mic(id),
        Showing::Singing(s) => s.has_mic(id),
        Showing::Results(_, mics) => mics.iter().any(|(_, m)| m.info.id == id),
    };
    if let Showing::Settings(settings) = screen
        && matches!(
            *event,
            Event::AudioDeviceAdded {
                iscapture: true,
                ..
            } | Event::AudioDeviceRemoved {
                iscapture: true,
                ..
            }
        )
    {
        settings.forget_mics();
        return;
    }
    match *event {
        Event::AudioDeviceAdded {
            which,
            iscapture: true,
            ..
        } if session.mic_choice == MicChoice::All && !has_mic(screen, which) => {
            let found = mic::list(audio).into_iter().find(|m| m.id == which);
            let Some(info) = found.filter(|m| !m.is_controller()) else {
                return;
            };
            // Settings › Microphones turned it off.
            if session.settings.mics.player.get(&info.name) == Some(&settings::MIC_OFF) {
                info!("microphone plugged in, not used: {}", info.name);
                return;
            }
            match open_mic(audio, &info, session) {
                Ok(opened) => {
                    info!("microphone plugged in: {}", info.name);
                    match screen {
                        Showing::Players(p) => {
                            p.add_mic(opened, &session.records, session.guest_difficulty());
                        }
                        Showing::Singing(s) => {
                            s.add_mic(opened, text);
                        }
                        Showing::Results(_, mics) => {
                            if let Some(slot) = (0..4).find(|s| !mics.iter().any(|(m, _)| m == s)) {
                                mics.push((slot, opened));
                            }
                        }
                        Showing::Start(_)
                        | Showing::Songs
                        | Showing::Settings(_)
                        | Showing::WiiSetup(..) => {}
                    }
                }
                Err(error) => warn!("{error:#}"),
            }
        }
        Event::AudioDeviceRemoved {
            which,
            iscapture: true,
            ..
        } => match screen {
            Showing::Players(p) => p.remove_mic(which),
            Showing::Singing(s) if s.has_mic(which) => {
                info!("microphone unplugged");
                s.remove_mic(which, text);
            }
            Showing::Results(_, mics) => mics.retain(|(_, m)| m.info.id != which),
            _ => session.benched.retain(|(_, m)| m.info.id != which),
        },
        _ => {}
    }
}

/// Starts, fades in or stops the song list's preview.
fn update_preview(
    preview: &mut Option<Preview>,
    wanted: Option<(PathBuf, f64)>,
    audio: &sdl3::AudioSubsystem,
    session: &Session,
    dt: f32,
) {
    let most = preview_volume(session);
    let output = session.settings.sound.output.as_deref();
    let same = match (&*preview, &wanted) {
        (Some(p), Some((path, _))) => p.audio == *path,
        (None, None) => true,
        _ => false,
    };
    if !same {
        *preview = None;
        if let Some((path, from_s)) = wanted {
            let track = TrackFile {
                path: path.clone(),
                role: Role::Music,
            };
            match Playback::start_on(audio, &[track], (from_s, None), 0.0, session.origin, output) {
                Ok(playback) => {
                    playback.set_volume(Role::Music, 0.0);
                    *preview = Some(Preview {
                        audio: path,
                        playback,
                        volume: 0.0,
                    });
                }
                Err(error) => warn!("no preview: {error:#}"),
            }
        }
    }
    if let Some(p) = preview
        && p.volume != most
    {
        // Up slowly at first; down at once when the setting is lowered.
        p.volume = (p.volume + dt.min(0.1) * most / PREVIEW_FADE_S).min(most);
        p.playback.set_volume(Role::Music, p.volume);
    }
    // Every frame, so turning "Same loudness" on or off is heard at once.
    if let Some(p) = preview {
        p.playback.set_gain(session.gain_for(&p.audio));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scoring::Outcome;
    use crate::screens::sing::PlayerResult;

    fn result(slot: usize, total: u32) -> PlayerResult {
        PlayerResult {
            slot,
            voice: 0,
            difficulty: Difficulty::Medium,
            outcome: Outcome {
                total,
                ..Outcome::default()
            },
            earned: Vec::new(),
            highlight: None,
        }
    }

    #[test]
    fn only_profiles_with_points_are_saved_and_judged() {
        let mut records = Records::default();
        let mika = records.new_profile("Mika", 8);
        records.profiles.push(mika);
        records.performances.push(Performance {
            profile_id: 1,
            song_hash: "song".to_owned(),
            score: 4000,
            difficulty: Difficulty::Medium,
            voice: 0,
            players: 1,
            outcome: Outcome::default(),
            sung_at: 1,
        });
        let results = Results {
            players: vec![result(0, 5000), result(1, 9000), result(2, 0)],
            teams: None,
        };
        let seats = [
            Some(Seat::Profile(1)),
            Some(Seat::Guest),
            Some(Seat::Profile(1)),
            None,
        ];
        let judged = judge(&records, &results, &seats, "song", 99);
        assert_eq!(judged.improved, [Some(1000), None, None]);
        assert_eq!(judged.personal_best, [true, false, false]);
        assert!(judged.song_record);
        assert_eq!(judged.performances.len(), 1);
        assert_eq!(judged.performances[0].score, 5000);
        assert_eq!(judged.performances[0].players, 3);
        // The guest's 9000 can be saved later; the silent mic's can't.
        assert_eq!(judged.guests[1].as_ref().map(|p| p.score), Some(9000));
        assert!(judged.guests[2].is_none());
        // `sing`: no seats, nothing saved.
        let judged = judge(&records, &results, &[None; 4], "song", 99);
        assert!(judged.performances.is_empty() && !judged.song_record);
    }
}

/// The sound effects' stream, opened on the "Output" setting's device and
/// again when that changes. One that won't open is reported once and the
/// game goes on without (rule 5).
#[derive(Default)]
struct EffectsOutput {
    effects: Option<Effects>,
    /// The output last tried, opened or not.
    tried: Option<Option<String>>,
}

impl EffectsOutput {
    fn play(&mut self, audio: &sdl3::AudioSubsystem, settings: &Settings, cues: &[sound::Cue]) {
        if cues.is_empty() {
            return;
        }
        let wanted = settings.sound.output.clone();
        if self.tried.as_ref() != Some(&wanted) {
            self.effects = None;
            self.effects = match Effects::open(audio, wanted.as_deref()) {
                Ok(effects) => Some(effects),
                Err(error) => {
                    warn!("no sound effects: {error:#}");
                    None
                }
            };
            self.tried = Some(wanted);
        }
        let gain = crate::store::settings::volume(settings.sound.effects);
        if let Some(effects) = &mut self.effects {
            for cue in cues {
                effects.play(*cue, gain);
            }
        }
    }
}

/// How long a beat's pulse lasts, in seconds.
const BEAT_FADE_S: f64 = 0.22;

/// How hard the music's beat hits at `position` (1 on it, falling to 0):
/// from the beats found when scanning, else as the decoder finds them.
fn beat_now(
    preview: &mut Preview,
    position: f64,
    maps: &HashMap<PathBuf, library::beats::Analysis>,
) -> Option<f32> {
    let beat = match maps.get(&preview.audio) {
        Some(found) => audio::beats::last_of(&found.beats, position)?,
        None => preview.playback.beat_before(position)?,
    };
    Some(audio::beats::felt(beat, position, BEAT_FADE_S))
}

/// How hard the preview's beat hits now, 1 to 0, coming in with its
/// sound as it fades in; 0 with no preview or no beat.
fn preview_beat(preview: &mut Option<Preview>, session: &Session) -> f32 {
    let most = preview_volume(session);
    match preview {
        Some(p) if most > 0.0 => {
            let position = p.playback.position_s();
            let hit = beat_now(p, position, &session.analyses).unwrap_or(0.0);
            hit * (p.volume / most).min(1.0)
        }
        _ => 0.0,
    }
}

/// Reads a song file's notes on a worker thread (rule 4): the song playing
/// behind a menu, for its notes and beat. One at a time; asking for another
/// leaves the last to finish unheard.
#[derive(Default)]
struct Tunes {
    /// The song file asked for last.
    path: Option<PathBuf>,
    pending: Option<Receiver<Option<Tune>>>,
    tune: Option<Tune>,
}

impl Tunes {
    /// The tune of the song at `path`, once read; `None` until then, or if
    /// it can't be read.
    fn want(&mut self, path: Option<&Path>) -> Option<&Tune> {
        if self.path.as_deref() != path {
            self.path = path.map(Path::to_path_buf);
            self.tune = None;
            self.pending = path.and_then(|path| {
                let (send, receive) = channel();
                let path = path.to_path_buf();
                let read = move || {
                    let tune = std::fs::read(&path)
                        .ok()
                        .and_then(|bytes| song::parse(&bytes).ok())
                        .map(|parsed| Tune::of(&parsed.song));
                    let _ = send.send(tune);
                };
                match std::thread::Builder::new().name("tune".into()).spawn(read) {
                    Ok(_) => Some(receive),
                    Err(error) => {
                        warn!("could not read the notes: {error}");
                        None
                    }
                }
            });
        }
        if let Some(pending) = &self.pending
            && let Ok(tune) = pending.try_recv()
        {
            self.tune = tune;
            self.pending = None;
        }
        self.tune.as_ref()
    }
}

/// The song playing behind the start screen: one at random, then another
/// when it ends.
#[derive(Default)]
struct StartSong {
    song: Option<LibrarySong>,
    /// Songs that wouldn't play; after a few it stops trying.
    failures: u32,
}

impl StartSong {
    const MOST_FAILURES: u32 = 5;

    /// Picks the song to play now. `finished`: the one playing has ended.
    fn pick(&mut self, allowed: bool, finished: bool, songs: &mut SongsScreen) {
        if !allowed {
            self.song = None;
        } else if (self.song.is_none() || finished) && self.failures < Self::MOST_FAILURES {
            let last = self.song.take().map(|s| s.path);
            self.song = songs.random_song(last.as_deref());
        }
    }

    /// The song picked wouldn't play: another next time.
    fn failed(&mut self) {
        self.song = None;
        self.failures += 1;
    }

    fn take(&mut self) -> Option<LibrarySong> {
        self.failures = 0;
        self.song.take()
    }
}

/// How far along the flow a screen is (start, songs, players, singing,
/// results): a step on slides in from the right, a step back from the left.
fn flow_step(screen: &Showing) -> u8 {
    match screen {
        Showing::Start(_) => 0,
        Showing::Songs => 1,
        Showing::Settings(_) | Showing::Players(_) => 2,
        Showing::Singing(_) => 3,
        Showing::Results(_, _) => 4,
        Showing::WiiSetup(..) => 3,
    }
}
