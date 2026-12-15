//! Karaoke Star: start-up, argument parsing and main loop.
//!
//! `karaoke-star` opens the window (so far it only clears the screen).
//! `karaoke-star check <folder>` checks songs without a window.

use std::process::ExitCode;

use anyhow::{Context, Result, anyhow};
use karaoke_star::{APP_NAME, check, gpu, media};
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::Keycode;
use sdl3::pixels::Color;
use tracing::info;

/// The window opens at the design size, SPEC section 8.
const DESIGN_WIDTH: u32 = 1280;
const DESIGN_HEIGHT: u32 = 720;

/// Placeholder until `theme.rs` exists: the Clean theme's `ui.ground` (#101c2a).
/// From milestone 3 this colour comes from `themes/*.toml`.
const CLEAR_COLOR: Color = Color::RGB(0x10, 0x1c, 0x2a);

const USAGE: &str = "\
Usage:
  karaoke-star                  start the game
  karaoke-star check <folder>   check the songs in a folder and report problems";

fn main() -> Result<ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => run_app().map(|()| ExitCode::SUCCESS),
        ["check", folder] => check::main(folder),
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

fn run_app() -> Result<()> {
    init_logging();
    info!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));

    // FFmpeg first: a missing codec is a warning, not a reason to stop.
    media::init().context("could not start FFmpeg")?;

    let sdl = sdl3::init().map_err(|e| anyhow!("could not start SDL: {e}"))?;
    let video = sdl
        .video()
        .map_err(|e| anyhow!("could not start SDL video: {e}"))?;
    info!(
        "SDL {} (video driver: {})",
        sdl3::version::version(),
        video.current_video_driver()
    );

    let window = video
        .window(APP_NAME, DESIGN_WIDTH, DESIGN_HEIGHT)
        .resizable()
        .high_pixel_density()
        .build()
        .context("could not open the window")?;

    let gpu = gpu::Gpu::new(&video, &window)?;
    info!("GPU driver: {}", gpu.driver_name());

    let mut events = sdl
        .event_pump()
        .map_err(|e| anyhow!("could not read SDL events: {e}"))?;

    // Draw only when something changed (SPEC section 12: when nothing moves,
    // don't redraw). For now that is the first frame and window changes.
    let mut needs_redraw = true;
    'running: loop {
        if needs_redraw {
            gpu.clear(&window, CLEAR_COLOR)?;
            needs_redraw = false;
        }

        // Sleep until something happens, then handle everything that is queued.
        let first = events.wait_event();
        for event in std::iter::once(first).chain(events.poll_iter()) {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => break 'running,
                Event::Window {
                    win_event:
                        WindowEvent::Exposed
                        | WindowEvent::Resized(..)
                        | WindowEvent::PixelSizeChanged(..)
                        | WindowEvent::Restored,
                    ..
                } => needs_redraw = true,
                _ => {}
            }
        }
    }

    info!("bye");
    Ok(())
}

/// Log to the terminal. `RUST_LOG=debug cargo run` shows more.
fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
