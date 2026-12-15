//! Karaoke Star: start-up, argument parsing and main loop.

use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use karaoke_star::theme::Theme;
use karaoke_star::{app, check, play, sing, testsong};
use sdl3::event::Event;
use sdl3::keyboard::Keycode;
use tracing::info;

const USAGE: &str = "\
Usage:
  karaoke-star                          start the game
  karaoke-star check <folder>           check the songs in a folder and report problems
  karaoke-star sing <song.txt>          sing one song (notes and lyrics; no mic yet)
  karaoke-star play <song.txt>          play a song's audio and log the clock (for testing)
  karaoke-star make-test-song <folder>  write the generated test song and duet into a folder";

fn main() -> Result<ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] => {
            app::init_logging();
            run_game().map(|()| ExitCode::SUCCESS)
        }
        ["check", folder] => check::main(folder),
        ["sing", song] => {
            app::init_logging();
            sing::run(Path::new(song)).map(|()| ExitCode::SUCCESS)
        }
        ["play", song] => {
            app::init_logging();
            play::run(Path::new(song)).map(|()| ExitCode::SUCCESS)
        }
        ["make-test-song", folder] => {
            testsong::write(Path::new(folder)).map(|()| ExitCode::SUCCESS)
        }
        ["-h" | "--help" | "help"] => {
            println!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        _ => {
            eprintln!("{USAGE}");
            Ok(ExitCode::from(2))
        }
    }
}

/// The game. So far it opens the window and clears it; Esc closes it.
fn run_game() -> Result<()> {
    let mut app = app::open(None)?;
    let background = Theme::clean().ui.ground;

    // Draw only when something changed (SPEC section 12: when nothing moves,
    // don't redraw). For now that is the first frame and window changes.
    let mut needs_redraw = true;
    'running: loop {
        if needs_redraw {
            app.gpu.clear(&app.window, background)?;
            needs_redraw = false;
        }

        // Sleep until something happens, then handle everything that is queued.
        let first = app.events.wait_event();
        for event in std::iter::once(first).chain(app.events.poll_iter()) {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => break 'running,
                event => needs_redraw |= app::needs_redraw(&event),
            }
        }
    }

    info!("bye");
    Ok(())
}
