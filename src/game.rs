//! The game: songs → players → singing → results → songs (SPEC section 8).
//! The start screen (milestone 11) will come first, and settings
//! (milestone 10) open from the song list.
//!
//! `karaoke-star sing <song>` runs the same loop for one song, without the
//! players screen, leaving after its results.

use std::collections::HashMap;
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
use crate::input::{Device, Input, actions};
use crate::library::files::{Lookup, find_file};
use crate::library::thumbs::{Picture, Thumbs};
use crate::library::{self, LibraryEvent, LibrarySong};
use crate::play::tracks_for_song;
use crate::scoring::Difficulty;
use crate::screens::covers::Covers;
use crate::screens::players::{PlayersNext, PlayersScreen};
use crate::screens::results::{PlayerInfo, ResultsInfo, ResultsNext, ResultsScreen};
use crate::screens::sing::background::BackgroundFiles;
use crate::screens::sing::singers::default_part;
use crate::screens::sing::{Next, Results, SingScreen, SingerSetup};
use crate::screens::songs::{SongsNext, SongsScreen};
use crate::sing::{MicChoice, SingOptions, chosen};
use crate::song::identity::identity;
use crate::song::{self, Song};
use crate::store::Paths;
use crate::store::records::{self, Performance, Records, Seat};
use crate::store::settings::Settings;
use crate::store::writer::{self, Write, Writer};
use crate::strings;
use crate::theme::{Rgba, Theme};

/// While nothing moves, wake up this often anyway.
const IDLE_WAIT: Duration = Duration::from_millis(250);
/// The preview's loudness, and how long it takes to fade in. A setting in
/// milestone 10.
const PREVIEW_VOLUME: f32 = 0.6;
const PREVIEW_FADE_S: f32 = 1.0;
/// A guest's difficulty until settings can change it (milestone 10).
const GUEST_DIFFICULTY: Difficulty = Difficulty::Medium;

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
    /// `sing`: leave after the results, and no players screen.
    one_song: bool,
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

    let (one_song, options) = match start {
        Start::OneSong(path, options) => (Some(prepare(&path, None)?), options),
        Start::Songs => (None, SingOptions::default()),
    };
    let title = one_song
        .as_ref()
        .map(|p| format!("{} - {}", p.song.artist, p.song.title));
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
    let mut covers = Covers::new(thumbs);
    let mut songs = SongsScreen::new(theme.clone(), folders);
    let library = match &paths {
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
        benched: Vec::new(),
        one_song: one_song.is_some(),
    };
    let mut screen = Showing::Songs;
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

    let mut preview: Option<Preview> = None;
    let mut last_frame = Instant::now();
    let mut redraw = true;
    loop {
        let animating = match &screen {
            Showing::Songs => {
                songs.is_animating()
                    || covers.is_loading()
                    || preview.as_ref().is_some_and(|p| p.volume < PREVIEW_VOLUME)
            }
            Showing::Players(p) => p.is_animating() || covers.is_loading(),
            Showing::Singing(s) => s.is_animating(),
            Showing::Results(r, _) => r.is_animating() || covers.is_loading(),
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
            handle_mic_event(event, &audio, &mut session, &mut screen, &mut text);
        }
        presses.extend(input.repeats());
        redraw |= !presses.is_empty() || !typed.is_empty();

        if let Some(library) = &library {
            while let Ok(event) = library.try_recv() {
                match event {
                    LibraryEvent::Records(records) => {
                        info!(
                            "{} profiles, {} scores",
                            records.profiles.len(),
                            records.performances.len()
                        );
                        session.records = *records;
                        songs.set_bests(session.records.song_bests());
                    }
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
        let changed_from = std::mem::discriminant(&screen);
        screen = match screen {
            Showing::Songs => match songs.update(&presses, &typed, dt) {
                SongsNext::Stay => {
                    update_preview(
                        &mut preview,
                        songs.preview(),
                        &audio,
                        session.origin,
                        dt as f32,
                    );
                    Showing::Songs
                }
                SongsNext::Quit => break,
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
            Showing::Singing(mut singing) => match singing.update(&pressed, dt) {
                Next::Stay => Showing::Singing(singing),
                Next::Quit if session.one_song => break,
                // Aborted: nothing is saved (SPEC section 10).
                Next::Quit => {
                    session.benched.clear();
                    Showing::Songs
                }
                Next::Results => {
                    let results = singing.results();
                    let mut mics = singing.into_mics();
                    mics.append(&mut session.benched);
                    let shown = finish_song(&mut session, results, &mut text);
                    songs.set_bests(session.records.song_bests());
                    Showing::Results(Box::new(shown), mics)
                }
            },
            Showing::Results(mut results, mics) => match results.update(&pressed, dt) {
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
            },
        };
        redraw |= std::mem::discriminant(&screen) != changed_from;

        let animating = match &screen {
            Showing::Songs => songs.is_animating() || covers.is_loading(),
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
                Showing::Songs => songs.draw(&mut list, &mut text, symbols, &mut covers),
                Showing::Players(p) => {
                    p.draw(&mut list, &mut text, symbols, &mut covers, &session.records)
                }
                Showing::Singing(s) => s.draw(&mut list, &mut text),
                Showing::Results(r, _) => r.draw(&mut list, &mut text, &mut covers),
            }
            app.gpu.render(&app.window, &list, text.take_uploads())?;
            // A full glyph atlas leaves gaps: draw again next frame.
            redraw = list.is_incomplete();
        }
    }
    info!("bye");
    Ok(())
}

/// The players screen for the current song. Only songs from the list have
/// one; without, back to the list.
fn players_screen(session: &Session, mics: Vec<(usize, Mic)>) -> Showing {
    match session.current.as_ref().and_then(|p| p.listed.clone()) {
        Some(song) => Showing::Players(Box::new(PlayersScreen::new(
            session.theme.clone(),
            song,
            mics,
            &session.records,
            GUEST_DIFFICULTY,
        ))),
        None => Showing::Songs,
    }
}

/// Opens the mics to sing with (rule 5: one that won't open is reported),
/// at most four, in slots 0 to 3.
fn open_mics(audio: &sdl3::AudioSubsystem, session: &Session) -> Vec<(usize, Mic)> {
    let mut mics = Vec::new();
    for info in chosen(&mic::list(audio), &session.mic_choice)
        .into_iter()
        .take(4)
    {
        match Mic::open(audio, &info, session.origin) {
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
    let playback =
        Playback::start_with_origin(audio, &prepared.tracks, start_s, song.end_s, session.origin)?;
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
    let screen = SingScreen::new(
        session.theme.clone(),
        song.clone(),
        playback,
        prepared.files.clone(),
        setups,
        session.difficulties,
        text,
    );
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
    let judged = judge(
        &session.records,
        &results,
        &session.seats,
        &hash,
        writer::now(),
    );
    results.pick_highlights(&judged.improved);
    for p in &results.players {
        info!("P{}: {} points", p.slot + 1, p.outcome.total);
    }
    for performance in judged.performances {
        session.writer.send(Write::Performance(performance.clone()));
        session.records.performances.push(performance);
    }
    let players = results
        .players
        .iter()
        .zip(&judged.personal_best)
        .map(|(p, &personal_best)| {
            let seat = session.seats.get(p.slot).copied().flatten();
            let name = session
                .singers
                .iter()
                .find(|s| s.slot == p.slot)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            let picture = match seat {
                Some(Seat::Profile(id)) => session
                    .records
                    .profile(id)
                    .map(|x| Picture::Avatar(x.avatar)),
                Some(Seat::Guest | Seat::Out) => Some(Picture::Guest),
                None => None,
            };
            PlayerInfo {
                name,
                picture,
                personal_best,
            }
        })
        .collect();
    let info = ResultsInfo {
        players,
        song_record: judged.song_record,
        can_change_players: !session.one_song,
    };
    ResultsScreen::new(session.theme.clone(), results, info, text)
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
    };
    let mut records_set: HashMap<usize, bool> = HashMap::new();
    for (i, p) in results.players.iter().enumerate() {
        let Some(Seat::Profile(id)) = seats.get(p.slot).copied().flatten() else {
            continue;
        };
        // A silent mic isn't a performance: 0 points are not saved.
        if p.outcome.total == 0 || song_hash.is_empty() {
            continue;
        }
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
        Showing::Songs => true,
        Showing::Players(p) => p.has_mic(id),
        Showing::Singing(s) => s.has_mic(id),
        Showing::Results(_, mics) => mics.iter().any(|(_, m)| m.info.id == id),
    };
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
            match Mic::open(audio, &info, session.origin) {
                Ok(opened) => {
                    info!("microphone plugged in: {}", info.name);
                    match screen {
                        Showing::Players(p) => {
                            p.add_mic(opened, &session.records, GUEST_DIFFICULTY);
                        }
                        Showing::Singing(s) => {
                            s.add_mic(opened, text);
                        }
                        Showing::Results(_, mics) => {
                            if let Some(slot) = (0..4).find(|s| !mics.iter().any(|(m, _)| m == s)) {
                                mics.push((slot, opened));
                            }
                        }
                        Showing::Songs => {}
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
        // `sing`: no seats, nothing saved.
        let judged = judge(&records, &results, &[None; 4], "song", 99);
        assert!(judged.performances.is_empty() && !judged.song_record);
    }
}
