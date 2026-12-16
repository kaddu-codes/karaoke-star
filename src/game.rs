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
use crate::audio::mic::{self, Mic, MicInfo};
use crate::audio::{self, Playback, Role, TrackFile};
use crate::crown::Crown;
use crate::devshot::DevShot;
use crate::gpu::draw::DrawList;
use crate::gpu::text::Text;
use crate::input::{Device, Input, Press};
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
use crate::screens::start::{StartNext, StartScreen};
use crate::sing::{MicChoice, SingOptions, chosen};
use crate::song::identity::identity;
use crate::song::{self, Song};
use crate::store::Paths;
use crate::store::records::{self, Performance, Records, Seat};
use crate::store::settings::{self, Settings, ThemeName, volume};
use crate::store::writer::{self, Write, Writer};
use crate::strings;
use crate::theme::{Rgba, Theme};

/// While nothing moves, wake up this often anyway.
const IDLE_WAIT: Duration = Duration::from_millis(250);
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
}

impl Session {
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
    let mut text = fonts
        .join()
        .map_err(|_| anyhow!("the font loader stopped unexpectedly"))?;
    app.video.text_input().start(&app.window);

    let thumbs = Thumbs::new(paths.as_ref().map(|p| p.cache.clone()));
    let mut covers = Covers::new(thumbs);
    let mut songs = SongsScreen::new(theme.clone(), folder_names(&settings));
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
    let mut last_frame = Instant::now();
    let mut redraw = true;
    let mut shot = DevShot::from_env();
    // The last press, for going back to the start screen when idle.
    let mut last_press = Instant::now();
    loop {
        let animating = match &screen {
            Showing::Start(_) => true,
            Showing::Songs => {
                songs.is_animating()
                    || covers.is_loading()
                    || preview
                        .as_ref()
                        .is_some_and(|p| p.volume < preview_volume(&session))
            }
            Showing::Settings(s) => s.is_animating() || covers.is_loading(),
            Showing::Players(p) => p.is_animating() || covers.is_loading(),
            Showing::Singing(s) => s.is_animating(),
            Showing::Results(r, _) => r.is_animating() || covers.is_loading(),
        };
        let mut events: Vec<Event> = Vec::new();
        if !animating && !redraw && !input.is_holding() && shot.is_none() {
            events.extend(app.events.wait_event_timeout(IDLE_WAIT));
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
            redraw = true;
        }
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
        if !presses.is_empty() {
            last_press = now;
        }
        screen = match screen {
            Showing::Start(mut start) => match start.update(&presses, dt) {
                StartNext::Stay => Showing::Start(start),
                StartNext::Continue => {
                    last_press = now;
                    Showing::Songs
                }
                StartNext::Quit => break,
            },
            // SPEC section 8: after 5 idle minutes, back to the start.
            Showing::Songs if now - last_press >= BACK_TO_START_AFTER => {
                preview = None;
                start_screen(&session)
            }
            Showing::Songs => match songs.update(&presses, &typed, dt) {
                SongsNext::Stay => {
                    let wanted = songs.preview().filter(|_| session.settings.sound.preview);
                    update_preview(&mut preview, wanted, &audio, &session, dt as f32);
                    Showing::Songs
                }
                SongsNext::Quit if session.one_song => break,
                SongsNext::Quit => {
                    preview = None;
                    start_screen(&session)
                }
                SongsNext::Settings => {
                    preview = None;
                    folders_when_opened = session.settings.song_folders.clone();
                    Showing::Settings(Box::new(SettingsScreen::new(
                        session.theme.clone(),
                        session.settings.clone(),
                        facts(&audio, &app, &session, &songs),
                        (songs.selected_cover(), session.pictures.clone()),
                    )))
                }
                SongsNext::Sing(song) => {
                    preview = None;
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
                        settings.set_mics(open_mics(&audio, &session));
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
                    SettingsNext::PickFolder => {
                        pick_folder(&app, &session.settings, picked_folders.clone());
                        Showing::Settings(settings)
                    }
                }
            }
            Showing::Players(mut players) => {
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
            Showing::Results(mut results, mics) => {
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
                        let (setups, benched) = sing_again(&session.singers, mics);
                        session.benched = benched;
                        start_singing(&audio, &mut session, setups, &mut text)?
                    }
                }
            }
        };
        redraw |= std::mem::discriminant(&screen) != changed_from;

        let animating = match &screen {
            Showing::Start(_) => true,
            Showing::Songs => songs.is_animating() || covers.is_loading(),
            Showing::Settings(s) => s.is_animating() || covers.is_loading(),
            Showing::Players(p) => p.is_animating() || covers.is_loading(),
            Showing::Singing(s) => s.is_animating(),
            Showing::Results(r, _) => r.is_animating() || covers.is_loading(),
        };
        if redraw || animating {
            let (width, height) = app.window.size_in_pixels();
            let mut list = DrawList::new(width, height, Rgba::TRANSPARENT);
            text.begin_frame();
            covers.begin_frame();
            let symbols = input.symbols();
            match &mut screen {
                Showing::Start(s) => s.draw(&mut list, &mut text, symbols, &mut covers),
                Showing::Songs => songs.draw(&mut list, &mut text, symbols, &mut covers),
                Showing::Settings(s) => s.draw(&mut list, &mut text, symbols, &mut covers),
                Showing::Players(p) => {
                    p.draw(&mut list, &mut text, symbols, &mut covers, &session.records)
                }
                Showing::Singing(s) => s.draw(&mut list, &mut text, symbols),
                Showing::Results(r, _) => r.draw(&mut list, &mut text, symbols, &mut covers),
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
/// On a worker thread: `xdg-open` may take a moment (rule 4).
fn open_folder(folder: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("open folder".into())
        .spawn(move || {
            if let Err(error) = std::fs::create_dir_all(&folder) {
                warn!("could not make {}: {error}", folder.display());
            }
            match std::process::Command::new("xdg-open").arg(&folder).status() {
                Ok(status) if status.success() => {}
                Ok(status) => warn!("xdg-open {}: {status}", folder.display()),
                Err(error) => warn!("could not run xdg-open: {error}"),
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
            Showing::Players(Box::new(screen))
        }
        None => Showing::Songs,
    }
}

/// Opens the mics to sing with (rule 5: one that won't open is reported),
/// at most four, in slots 0 to 3.
fn open_mics(audio: &sdl3::AudioSubsystem, session: &Session) -> Vec<(usize, Mic)> {
    let mut mics = Vec::new();
    let mut found = chosen(&mic::list(audio), &session.mic_choice);
    // Settings › Microphones › "Swap P1 and P2".
    if session.settings.mics.swap && found.len() >= 2 {
        found.swap(0, 1);
    }
    for info in found.into_iter().take(4) {
        match open_mic(audio, &info, session) {
            Ok(opened) => {
                info!("P{}: {}", mics.len() + 1, info.name);
                mics.push((mics.len(), opened));
            }
            Err(error) => warn!("{error:#}"),
        }
    }
    if mics.is_empty() {
        info!("no microphones: notes and lyrics only");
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
    let playback = Playback::start_on(
        audio,
        &prepared.tracks,
        (start_s, song.end_s),
        session.origin,
        session.settings.sound.output.as_deref(),
    )?;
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
        Showing::Start(_) | Showing::Songs | Showing::Settings(_) => true,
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
                        Showing::Start(_) | Showing::Songs | Showing::Settings(_) => {}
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
            match Playback::start_on(audio, &[track], (from_s, None), session.origin, output) {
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
