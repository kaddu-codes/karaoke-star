//! The game: song list → singing → results → song list (SPEC section 8).
//! Player selection (milestone 9) and the start screen (milestone 11) will
//! join the flow; until then every mic sings.
//!
//! `karaoke-star sing <song>` runs the same loop for one song, leaving
//! after its results.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use sdl3::event::Event;
use tracing::{info, warn};

use crate::app;
use crate::audio::mic::{self, Mic};
use crate::audio::{Playback, Role, TrackFile};
use crate::gpu::draw::DrawList;
use crate::gpu::text::Text;
use crate::input::{Input, actions};
use crate::library::files::{Lookup, find_file};
use crate::library::thumbs::Thumbs;
use crate::library::{self, LibraryEvent};
use crate::play::tracks_for_song;
use crate::screens::results::{ResultsNext, ResultsScreen};
use crate::screens::sing::background::BackgroundFiles;
use crate::screens::sing::{Next, SingScreen};
use crate::screens::songs::covers::Covers;
use crate::screens::songs::{SongsNext, SongsScreen};
use crate::sing::{MicChoice, SingOptions, chosen};
use crate::song::{self, Song};
use crate::store::Paths;
use crate::store::settings::Settings;
use crate::theme::{Rgba, Theme};

/// While nothing moves, wake up this often anyway.
const IDLE_WAIT: Duration = Duration::from_millis(250);
/// The preview's loudness, and how long it takes to fade in. A setting in
/// milestone 10.
const PREVIEW_VOLUME: f32 = 0.6;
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
    Songs,
    Singing(Box<SingScreen>),
    /// The results, holding the mics for "Sing again", and the song.
    Results(Box<ResultsScreen>, Vec<Mic>),
}

/// A song ready to sing: its notes and files.
struct Prepared {
    song: Song,
    tracks: Vec<TrackFile>,
    files: BackgroundFiles,
}

fn prepare(path: &Path) -> Result<Prepared> {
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
        song,
        tracks,
        files,
    })
}

/// The preview playing in the song list.
struct Preview {
    audio: PathBuf,
    playback: Playback,
    volume: f32,
}

pub fn run(start: Start) -> Result<()> {
    let theme = Theme::clean();
    let family = theme.font.clone();
    let fonts = std::thread::Builder::new()
        .name("font loader".into())
        .spawn(move || Text::load(&family))
        .context("could not start the font loader")?;

    let one_song = match &start {
        Start::OneSong(path, options) => Some((prepare(path)?, path.clone(), options.clone())),
        Start::Songs => None,
    };
    let title = one_song
        .as_ref()
        .map(|(p, ..)| format!("{} - {}", p.song.artist, p.song.title));
    let mut app = app::open(title.as_deref())?;
    app.gpu.clear(&app.window, theme.ui.ground)?;
    let audio = app
        .sdl
        .audio()
        .map_err(|e| anyhow!("could not start SDL audio: {e}"))?;
    let mut input = Input::new(&app.sdl);
    let mut text = fonts
        .join()
        .map_err(|_| anyhow!("the font loader stopped unexpectedly"))?;
    app.video.text_input().start(&app.window);

    // One clock for every playback, so mics opened once stay in step.
    let origin = Instant::now();
    let paths = Paths::find();
    let settings = paths
        .as_ref()
        .map(|p| Settings::load(&p.settings))
        .unwrap_or_default();
    let folders = settings
        .song_folders
        .iter()
        .map(|f| f.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let thumbs = Thumbs::new(paths.as_ref().map(|p| p.cache.clone()));
    let mut songs = SongsScreen::new(theme.clone(), Covers::new(thumbs), folders);
    let library = match (&one_song, &paths) {
        (None, Some(paths)) => Some(library::start(
            settings.song_folders.clone(),
            paths.database.clone(),
        )),
        (None, None) => {
            warn!("no home folder: songs can't be cached");
            None
        }
        (Some(_), _) => None,
    };

    let mut options = SingOptions::default();
    let mut current: Option<Prepared> = None;
    let mut screen = Showing::Songs;
    if let Some((prepared, _path, chosen_options)) = one_song {
        options = chosen_options;
        screen = start_singing(&audio, &prepared, origin, &options, None, &theme, &mut text)?;
        current = Some(prepared);
    }
    let leave_after_results = current.is_some();
    let mut preview: Option<Preview> = None;
    let mut last_frame = Instant::now();
    let mut redraw = true;
    loop {
        let animating = match &screen {
            Showing::Songs => {
                songs.is_animating() || preview.as_ref().is_some_and(|p| p.volume < PREVIEW_VOLUME)
            }
            Showing::Singing(s) => s.is_animating(),
            Showing::Results(r, _) => r.is_animating(),
        };
        let mut events: Vec<Event> = Vec::new();
        if !animating && !redraw && !input.is_holding() {
            events.extend(app.events.wait_event_timeout(IDLE_WAIT));
        }
        events.extend(app.events.poll_iter());

        let mut presses = Vec::new();
        let mut typed = String::new();
        for event in &events {
            if matches!(event, Event::Quit { .. }) {
                info!("bye");
                return Ok(());
            }
            redraw |= app::needs_redraw(event);
            presses.extend(input.handle(event));
            if let Event::TextInput { text: t, .. } = event {
                typed.push_str(t);
            }
            handle_mic_event(event, &audio, origin, &options.mics, &mut screen, &mut text);
        }
        presses.extend(input.repeats());
        redraw |= !presses.is_empty() || !typed.is_empty();

        if let Some(library) = &library {
            while let Ok(event) = library.try_recv() {
                match event {
                    LibraryEvent::Cached(list) => songs.set_songs(list, false),
                    LibraryEvent::Scanned(list) => songs.set_songs(list, true),
                }
                redraw = true;
            }
        }

        let now = Instant::now();
        let dt = (now - last_frame).as_secs_f64();
        last_frame = now;
        let pressed = actions(&presses);
        screen = match screen {
            Showing::Songs => match songs.update(&presses, &typed, dt) {
                SongsNext::Stay => {
                    update_preview(&mut preview, songs.preview(), &audio, origin, dt as f32);
                    Showing::Songs
                }
                SongsNext::Quit => break,
                SongsNext::Sing(song) => {
                    preview = None;
                    match prepare(&song.path) {
                        Ok(prepared) => {
                            let next = start_singing(
                                &audio, &prepared, origin, &options, None, &theme, &mut text,
                            );
                            current = Some(prepared);
                            redraw = true;
                            match next {
                                Ok(next) => next,
                                Err(error) => {
                                    warn!("{error:#}");
                                    Showing::Songs
                                }
                            }
                        }
                        // Rule 5: a broken song is reported and the list stays.
                        Err(error) => {
                            warn!("{error:#}");
                            Showing::Songs
                        }
                    }
                }
            },
            Showing::Singing(mut singing) => match singing.update(&pressed, dt) {
                Next::Stay => Showing::Singing(singing),
                Next::Quit if leave_after_results => break,
                Next::Quit => {
                    redraw = true;
                    Showing::Songs
                }
                Next::Results => {
                    let results = singing.results();
                    for p in &results.players {
                        info!("P{}: {} points", p.slot + 1, p.outcome.total);
                    }
                    let shown = ResultsScreen::new(theme.clone(), results, &mut text);
                    redraw = true;
                    Showing::Results(Box::new(shown), singing.into_mics())
                }
            },
            Showing::Results(mut results, mics) => match results.update(&pressed, dt) {
                ResultsNext::Stay => Showing::Results(results, mics),
                ResultsNext::NextSong if leave_after_results => break,
                ResultsNext::NextSong => {
                    // The mics close; the next song opens them again.
                    drop(mics);
                    redraw = true;
                    Showing::Songs
                }
                ResultsNext::SingAgain => match &current {
                    Some(prepared) => {
                        redraw = true;
                        start_singing(
                            &audio,
                            prepared,
                            origin,
                            &options,
                            Some(mics),
                            &theme,
                            &mut text,
                        )?
                    }
                    None => Showing::Songs,
                },
            },
        };

        let animating = match &screen {
            Showing::Songs => songs.is_animating(),
            Showing::Singing(s) => s.is_animating(),
            Showing::Results(r, _) => r.is_animating(),
        };
        if redraw || animating {
            let (width, height) = app.window.size_in_pixels();
            let mut list = DrawList::new(width, height, Rgba::TRANSPARENT);
            text.begin_frame();
            match &mut screen {
                Showing::Songs => songs.draw(&mut list, &mut text, input.symbols()),
                Showing::Singing(s) => s.draw(&mut list, &mut text),
                Showing::Results(r, _) => r.draw(&mut list, &mut text),
            }
            app.gpu.render(&app.window, &list, text.take_uploads())?;
            // A full glyph atlas leaves gaps: draw again next frame.
            redraw = list.is_incomplete();
        }
    }
    info!("bye");
    Ok(())
}

/// Starts a song: the playback, and the mics (opened now unless kept from
/// the last time).
fn start_singing(
    audio: &sdl3::AudioSubsystem,
    prepared: &Prepared,
    origin: Instant,
    options: &SingOptions,
    kept: Option<Vec<Mic>>,
    theme: &Theme,
    text: &mut Text,
) -> Result<Showing> {
    let song = &prepared.song;
    let start_s = song.start_s.unwrap_or(0.0);
    let playback =
        Playback::start_with_origin(audio, &prepared.tracks, start_s, song.end_s, origin)?;
    let mics = kept.unwrap_or_else(|| {
        let mut mics = Vec::new();
        for info in chosen(&mic::list(audio), &options.mics).into_iter().take(4) {
            // Rule 5: a mic that won't open is reported, and the song goes on.
            match Mic::open(audio, &info, origin) {
                Ok(opened) => {
                    info!("P{}: {}", mics.len() + 1, info.name);
                    mics.push(opened);
                }
                Err(error) => warn!("{error:#}"),
            }
        }
        if mics.is_empty() {
            info!("no microphones: notes and lyrics only");
        }
        mics
    });
    info!("singing {} - {}", song.artist, song.title);
    let screen = SingScreen::new(
        theme.clone(),
        song.clone(),
        playback,
        prepared.files.clone(),
        mics,
        options.difficulties,
        text,
    );
    Ok(Showing::Singing(Box::new(screen)))
}

/// Mics plugged in or out while singing or on the results.
fn handle_mic_event(
    event: &Event,
    audio: &sdl3::AudioSubsystem,
    origin: Instant,
    choice: &MicChoice,
    screen: &mut Showing,
    text: &mut Text,
) {
    let has_mic = |screen: &Showing, id: u32| match screen {
        Showing::Songs => true,
        Showing::Singing(s) => s.has_mic(id),
        Showing::Results(_, mics) => mics.iter().any(|m| m.info.id == id),
    };
    match *event {
        Event::AudioDeviceAdded {
            which,
            iscapture: true,
            ..
        } if *choice == MicChoice::All && !has_mic(screen, which) => {
            let found = mic::list(audio).into_iter().find(|m| m.id == which);
            let Some(info) = found.filter(|m| !m.is_controller()) else {
                return;
            };
            match Mic::open(audio, &info, origin) {
                Ok(opened) => {
                    info!("microphone plugged in: {}", info.name);
                    match screen {
                        Showing::Singing(s) => {
                            s.add_mic(opened, text);
                        }
                        Showing::Results(_, mics) if mics.len() < 4 => mics.push(opened),
                        _ => {}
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
            Showing::Singing(s) if s.has_mic(which) => {
                info!("microphone unplugged");
                s.remove_mic(which, text);
            }
            Showing::Results(_, mics) => mics.retain(|m| m.info.id != which),
            _ => {}
        },
        _ => {}
    }
}

/// Starts, fades in or stops the song list's preview.
fn update_preview(
    preview: &mut Option<Preview>,
    wanted: Option<(PathBuf, f64)>,
    audio: &sdl3::AudioSubsystem,
    origin: Instant,
    dt: f32,
) {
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
            match Playback::start_with_origin(audio, &[track], from_s, None, origin) {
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
        && p.volume < PREVIEW_VOLUME
    {
        p.volume = (p.volume + dt.min(0.1) * PREVIEW_VOLUME / PREVIEW_FADE_S).min(PREVIEW_VOLUME);
        p.playback.set_volume(Role::Music, p.volume);
    }
}
