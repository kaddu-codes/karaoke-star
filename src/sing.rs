//! `karaoke-star sing <song.txt>`: the singing screen for one song, until
//! the song list exists (milestone 8).

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use sdl3::event::Event;
use tracing::{info, warn};

use crate::app;
use crate::audio::Playback;
use crate::audio::mic::{self, Mic, MicInfo};
use crate::gpu::draw::DrawList;
use crate::gpu::text::Text;
use crate::input::{self, Controllers};
use crate::library::files::{Lookup, find_file};
use crate::play::tracks_for_song;
use crate::screens::sing::background::BackgroundFiles;
use crate::screens::sing::{Next, SingScreen};
use crate::song;
use crate::theme::{Rgba, Theme};

/// While nothing moves, wake up this often anyway.
const IDLE_WAIT: Duration = Duration::from_millis(250);

/// Which microphones sing, until player selection exists (milestone 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MicChoice {
    /// Every mic except controllers', including ones plugged in later.
    All,
    /// These, by their number in `karaoke-star mics` (from 1), in this
    /// order: the first is P1.
    Numbers(Vec<usize>),
}

impl MicChoice {
    /// Reads `2,3` into `Numbers([2, 3])`.
    pub fn parse(text: &str) -> Option<MicChoice> {
        let numbers: Option<Vec<usize>> = text
            .split(',')
            .map(|part| part.trim().parse().ok().filter(|n| *n >= 1))
            .collect();
        numbers.filter(|n| !n.is_empty()).map(MicChoice::Numbers)
    }
}

/// The mics to open at the start.
fn chosen(found: &[MicInfo], choice: &MicChoice) -> Vec<MicInfo> {
    match choice {
        MicChoice::All => found
            .iter()
            .filter(|m| !m.is_controller())
            .cloned()
            .collect(),
        MicChoice::Numbers(numbers) => numbers
            .iter()
            .filter_map(|n| {
                let found = found.get(n - 1).cloned();
                if found.is_none() {
                    warn!("there is no microphone {n}; see `karaoke-star mics`");
                }
                found
            })
            .collect(),
    }
}

pub fn run(song_path: &Path, choice: &MicChoice) -> Result<()> {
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
    let find = |name: &Option<String>| match name.as_deref().map(|n| find_file(folder, n)) {
        Some(Lookup::Found(path)) => Some(path),
        _ => None,
    };
    let files = BackgroundFiles {
        video: find(&song.video),
        background: find(&song.background),
        cover: find(&song.cover),
    };
    let theme = Theme::clean();

    // Reading the system's fonts is slow: do it while the window opens.
    let family = theme.font.clone();
    let fonts = std::thread::Builder::new()
        .name("font loader".into())
        .spawn(move || Text::load(&family))
        .context("could not start the font loader")?;

    let mut app = app::open(Some(&format!("{} - {}", song.artist, song.title)))?;
    app.gpu.clear(&app.window, theme.sing.background)?;
    let audio = app
        .sdl
        .audio()
        .map_err(|e| anyhow!("could not start SDL audio: {e}"))?;
    let mut controllers = Controllers::new(&app.sdl);
    let mut text = fonts
        .join()
        .map_err(|_| anyhow!("the font loader stopped unexpectedly"))?;

    let start_s = song.start_s.unwrap_or(0.0);
    let playback = Playback::start(&audio, &tracks, start_s, song.end_s)?;
    let origin = playback.origin();
    let mut mics = Vec::new();
    for info in chosen(&mic::list(&audio), choice).into_iter().take(4) {
        // Rule 5: a mic that won't open is reported, and the song goes on.
        match Mic::open(&audio, &info, origin) {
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
    info!(
        "singing {} - {}. Pause: Esc, F10 or Start; Enter resumes, Esc again quits. \
         Left/Right: seek 5 s. V: video, picture or plain background.",
        song.artist, song.title
    );
    let mut screen = SingScreen::new(theme, song, playback, files, mics, &mut text);

    let mut last_frame = Instant::now();
    let mut redraw = true;
    loop {
        // While something moves, take what's queued and draw at once; the
        // GPU waits for the display, which paces the loop. Otherwise sleep
        // until something happens.
        let mut events: Vec<Event> = Vec::new();
        if !screen.is_animating() && !redraw {
            events.extend(app.events.wait_event_timeout(IDLE_WAIT));
        }
        events.extend(app.events.poll_iter());

        let mut actions = Vec::new();
        for event in &events {
            if matches!(event, Event::Quit { .. }) {
                info!("bye");
                return Ok(());
            }
            controllers.handle(event);
            match *event {
                Event::AudioDeviceAdded {
                    which,
                    iscapture: true,
                    ..
                } if *choice == MicChoice::All && !screen.has_mic(which) => {
                    let found = mic::list(&audio).into_iter().find(|m| m.id == which);
                    if let Some(info) = found.filter(|m| !m.is_controller()) {
                        match Mic::open(&audio, &info, origin) {
                            Ok(opened) => {
                                info!("microphone plugged in: {}", info.name);
                                screen.add_mic(opened, &mut text);
                            }
                            Err(error) => warn!("{error:#}"),
                        }
                    }
                }
                Event::AudioDeviceRemoved {
                    which,
                    iscapture: true,
                    ..
                } if screen.has_mic(which) => {
                    info!("microphone unplugged");
                    screen.remove_mic(which, &mut text);
                }
                _ => {}
            }
            redraw |= app::needs_redraw(event);
            if let Some(action) = input::action_for(event) {
                actions.push(action);
            }
        }
        redraw |= !actions.is_empty();

        let now = Instant::now();
        let dt = (now - last_frame).as_secs_f64();
        last_frame = now;
        if screen.update(&actions, dt) == Next::Quit {
            break;
        }

        if redraw || screen.is_animating() {
            let (width, height) = app.window.size_in_pixels();
            let mut list = DrawList::new(width, height, Rgba::TRANSPARENT);
            text.begin_frame();
            screen.draw(&mut list, &mut text);
            app.gpu.render(&app.window, &list, text.take_uploads())?;
            // A full glyph atlas leaves gaps: draw again next frame.
            redraw = list.is_incomplete();
        }
    }
    info!("bye");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: u32, name: &str) -> MicInfo {
        MicInfo {
            id,
            name: name.to_owned(),
        }
    }

    #[test]
    fn mic_numbers_are_read() {
        assert_eq!(
            MicChoice::parse("2,3"),
            Some(MicChoice::Numbers(vec![2, 3]))
        );
        assert_eq!(MicChoice::parse(" 1 "), Some(MicChoice::Numbers(vec![1])));
        assert_eq!(MicChoice::parse("0"), None);
        assert_eq!(MicChoice::parse("a"), None);
        assert_eq!(MicChoice::parse(""), None);
    }

    #[test]
    fn all_leaves_out_controllers_numbers_pick_in_order() {
        let found = [
            info(10, "Built-in Audio Analog Stereo"),
            info(11, "DualSense Wireless Controller Mono"),
            info(12, "Logitech USB Microphone Mono"),
        ];
        let ids = |list: Vec<MicInfo>| list.iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids(chosen(&found, &MicChoice::All)), [10, 12]);
        // Asked for by number, even a controller's mic is used.
        let numbers = MicChoice::Numbers(vec![3, 2, 9]);
        assert_eq!(ids(chosen(&found, &numbers)), [12, 11]);
    }
}
