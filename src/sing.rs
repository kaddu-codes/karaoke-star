//! `karaoke-star sing <song.txt>`: the singing screen for one song, until
//! the song list exists (milestone 8).

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use sdl3::event::Event;
use tracing::{info, warn};

use crate::app;
use crate::audio::Playback;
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
    info!(
        "singing {} - {}. Pause: Esc, F10 or Start; Enter resumes, Esc again quits. \
         Left/Right: seek 5 s. V: video, picture or plain background.",
        song.artist, song.title
    );
    let mut screen = SingScreen::new(theme, song, playback, files, &mut text);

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
