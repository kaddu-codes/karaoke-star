//! `karaoke-star play <song.txt>`: milestone 2's test harness. Plays a song
//! in an empty window and logs the clock once a second, so sync, pause and
//! seeking can be checked by ear before any notes are drawn.
//!
//! Keys are read directly here because this is a developer tool, not a
//! screen. The singing screen (`sing`) is the real thing and uses actions.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use sdl3::event::Event;
use sdl3::keyboard::Keycode;
use tracing::{info, warn};

use crate::app;
use crate::audio::{Playback, Role, TrackFile};
use crate::library::files::{Lookup, find_file};
use crate::song::{self, Song, timing};
use crate::theme::Theme;

const SEEK_STEP_S: f64 = 5.0;

pub fn run(song_path: &Path) -> Result<()> {
    let bytes = std::fs::read(song_path)
        .with_context(|| format!("could not read {}", song_path.display()))?;
    let parsed = match song::parse(&bytes) {
        Ok(parsed) => parsed,
        Err(rejected) => bail!("{} can't be played: {rejected}", song_path.display()),
    };
    for warning in &parsed.warnings {
        warn!("{}: {}", song_path.display(), warning.message);
    }
    let song = parsed.song;
    let folder = song_path.parent().unwrap_or(Path::new("."));
    let tracks = tracks_for_song(folder, &song)?;

    let mut app = app::open(Some(&format!("{} - {}", song.artist, song.title)))?;
    let audio = app
        .sdl
        .audio()
        .map_err(|e| anyhow::anyhow!("could not start SDL audio: {e}"))?;
    info!("SDL audio driver: {}", audio.current_audio_driver());

    let start_s = song.start_s.unwrap_or(0.0);
    let mut playback = Playback::start(&audio, &tracks, start_s, song.end_s)?;
    info!(
        "playing {} - {}. Space: pause. Left/Right: {SEEK_STEP_S} s. Home: restart. \
         V: original singer on/off. Esc: quit.",
        song.artist, song.title
    );

    let background = Theme::clean().ui.ground;
    let mut log = PositionLog::new();
    let mut needs_redraw = true;
    let mut finished_logged = false;
    let mut vocals_on = true;

    'running: loop {
        if needs_redraw {
            app.gpu.clear(&app.window, background)?;
            needs_redraw = false;
        }

        // Wake up at least every 10 ms to read the clock.
        let first = app.events.wait_event_timeout(Duration::from_millis(10));
        let events: Vec<Event> = first.into_iter().chain(app.events.poll_iter()).collect();
        let position = playback.position_s();
        for event in events {
            needs_redraw |= app::needs_redraw(&event);
            let Event::KeyDown {
                keycode: Some(key),
                repeat: false,
                ..
            } = event
            else {
                if matches!(event, Event::Quit { .. }) {
                    break 'running;
                }
                continue;
            };
            match key {
                Keycode::Escape => break 'running,
                Keycode::Space => {
                    let paused = !playback.is_paused();
                    playback.set_paused(paused);
                    info!(
                        "{} at {position:.3} s",
                        if paused { "paused" } else { "playing" }
                    );
                }
                Keycode::Left => {
                    playback.seek(position - SEEK_STEP_S);
                    log.seeked();
                    finished_logged = false;
                }
                Keycode::Right => {
                    playback.seek(position + SEEK_STEP_S);
                    log.seeked();
                }
                Keycode::Home => {
                    playback.seek(start_s);
                    log.seeked();
                    finished_logged = false;
                }
                Keycode::V => {
                    vocals_on = !vocals_on;
                    playback.set_volume(Role::Vocals, if vocals_on { 1.0 } else { 0.0 });
                    let has_vocals = tracks.iter().any(|t| t.role == Role::Vocals);
                    info!(
                        "original singer {}{}",
                        if vocals_on { "on" } else { "off" },
                        if has_vocals {
                            ""
                        } else {
                            " (this song has no separate vocals)"
                        }
                    );
                }
                _ => {}
            }
        }

        log.update(&song, position, playback.underruns(), !playback.is_paused());
        if playback.is_finished() && !finished_logged {
            info!("song finished at {position:.3} s. Home: play again. Esc: quit.");
            finished_logged = true;
        }
    }

    info!("bye");
    Ok(())
}

/// Which files to play. SPEC section 4: separate vocals and instrumental if
/// both exist, else the audio file, else the video's sound.
pub fn tracks_for_song(folder: &Path, song: &Song) -> Result<Vec<TrackFile>> {
    let find = |name: &Option<String>| match name.as_deref().map(|n| find_file(folder, n)) {
        Some(Lookup::Found(path)) => Some(path),
        _ => None,
    };
    if let (Some(instrumental), Some(vocals)) = (find(&song.instrumental), find(&song.vocals)) {
        info!("playing separate instrumental and vocals tracks");
        return Ok(vec![
            TrackFile {
                path: instrumental,
                role: Role::Music,
            },
            TrackFile {
                path: vocals,
                role: Role::Vocals,
            },
        ]);
    }
    if let Some(path) = find(&song.audio) {
        return Ok(vec![TrackFile {
            path,
            role: Role::Music,
        }]);
    }
    if let Some(path) = find(&song.video) {
        info!("no audio file found; playing the video's sound");
        return Ok(vec![TrackFile {
            path,
            role: Role::Music,
        }]);
    }
    bail!(
        "no audio file found for {} - {}. Try `karaoke-star check` on its folder",
        song.artist,
        song.title
    )
}

/// Logs the position once a second, with how far it moved compared with the
/// wall clock. A steady clock moves 1.000 s per second while playing.
struct PositionLog {
    last_at: Instant,
    last_position: Option<f64>,
    last_underruns: u64,
    /// Skip the next comparison: a seek moves the position on purpose.
    skip_next: bool,
}

impl PositionLog {
    fn new() -> Self {
        PositionLog {
            last_at: Instant::now(),
            last_position: None,
            last_underruns: 0,
            skip_next: true,
        }
    }

    fn seeked(&mut self) {
        self.skip_next = true;
    }

    fn update(&mut self, song: &Song, position: f64, underruns: u64, playing: bool) {
        let elapsed = self.last_at.elapsed();
        if elapsed < Duration::from_secs(1) {
            return;
        }
        let beat = timing::seconds_to_beat(song, position);
        let moved = self.last_position.map(|last| position - last);
        match moved {
            Some(moved) if !self.skip_next && playing => {
                let drift_ms = (moved - elapsed.as_secs_f64()) * 1000.0;
                info!(
                    "position {position:8.3} s   beat {beat:8.1}   moved {moved:.3} s in {:.3} s ({drift_ms:+.1} ms)",
                    elapsed.as_secs_f64()
                );
            }
            _ => info!("position {position:8.3} s   beat {beat:8.1}"),
        }
        if underruns != self.last_underruns {
            warn!(
                "the decoder was late {} times in the last second: you may hear gaps",
                underruns - self.last_underruns
            );
            self.last_underruns = underruns;
        }
        self.last_at = Instant::now();
        self.last_position = Some(position);
        self.skip_next = false;
    }
}
