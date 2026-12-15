//! Karaoke Star: start-up and main loop.
//!
//! Milestone 0: open a window, link FFmpeg, clear the screen on the GPU,
//! close on Esc.

mod gpu;
mod media;

use anyhow::{Context, Result, anyhow};
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::Keycode;
use sdl3::pixels::Color;
use tracing::info;

/// The app's name, used for the window title. SPEC section 1.
pub const APP_NAME: &str = "Karaoke Star";

/// The window opens at the design size, SPEC section 8.
const DESIGN_WIDTH: u32 = 1280;
const DESIGN_HEIGHT: u32 = 720;

/// Placeholder until `theme.rs` exists: the Clean theme's `ui.ground` (#101c2a).
/// From milestone 3 this colour comes from `themes/*.toml`.
const CLEAR_COLOR: Color = Color::RGB(0x10, 0x1c, 0x2a);

fn main() -> Result<()> {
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
