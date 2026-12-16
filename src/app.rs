//! Opening the window: shared by the game and the `play` test command.

use anyhow::{Context, Result, anyhow};
use sdl3::event::{Event, WindowEvent};
use tracing::{info, warn};

use crate::{APP_NAME, gpu, media};

/// The window opens at the design size, SPEC section 8.
const DESIGN_WIDTH: u32 = 1280;
const DESIGN_HEIGHT: u32 = 720;

/// Field order matters: Rust drops fields from the top down, and the GPU
/// must let go of the window before the window closes, and SDL stop last.
pub struct App {
    pub gpu: gpu::Gpu,
    pub window: sdl3::video::Window,
    pub events: sdl3::EventPump,
    pub video: sdl3::VideoSubsystem,
    pub sdl: sdl3::Sdl,
}

/// Starts FFmpeg and SDL and opens the window. `subtitle` goes after the
/// app's name in the title bar.
pub fn open(subtitle: Option<&str>) -> Result<App> {
    info!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));

    // FFmpeg first: a missing codec is a warning, not a reason to stop.
    media::init().context("could not start FFmpeg")?;

    // The identifier ties the window to `karaoke-star.desktop`, for the
    // dock's icon on Wayland.
    let metadata = sdl3::set_app_metadata(
        Some(APP_NAME),
        Some(env!("CARGO_PKG_VERSION")),
        Some("karaoke-star"),
    );
    if let Err(error) = metadata {
        warn!("could not set the app's name for SDL: {error}");
    }
    let sdl = sdl3::init().map_err(|e| anyhow!("could not start SDL: {e}"))?;
    let video = sdl
        .video()
        .map_err(|e| anyhow!("could not start SDL video: {e}"))?;
    info!(
        "SDL {} (video driver: {})",
        sdl3::version::version(),
        video.current_video_driver()
    );

    let title = match subtitle {
        Some(subtitle) => format!("{APP_NAME} – {subtitle}"),
        None => APP_NAME.to_owned(),
    };
    // For screenshots at other sizes while developing: `KS_SIZE=1920x1080`.
    let (width, height) = std::env::var("KS_SIZE")
        .ok()
        .and_then(|size| {
            let (w, h) = size.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((DESIGN_WIDTH, DESIGN_HEIGHT));
    let mut window = video
        .window(&title, width, height)
        .resizable()
        .high_pixel_density()
        .build()
        .context("could not open the window")?;
    set_icon(&mut window);

    let gpu = gpu::Gpu::new(&video, &window)?;
    info!("GPU driver: {}", gpu.driver_name());

    let events = sdl
        .event_pump()
        .map_err(|e| anyhow!("could not read SDL events: {e}"))?;

    Ok(App {
        gpu,
        window,
        events,
        video,
        sdl,
    })
}

/// True for window events after which the picture must be drawn again.
pub fn needs_redraw(event: &Event) -> bool {
    matches!(
        event,
        Event::Window {
            win_event: WindowEvent::Exposed
                | WindowEvent::Resized(..)
                | WindowEvent::PixelSizeChanged(..)
                | WindowEvent::Restored,
            ..
        }
    )
}

/// Log to the terminal. `RUST_LOG=debug` shows more.
pub fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

/// The app's icon on the window, where the desktop shows one. A failure
/// only costs the icon.
fn set_icon(window: &mut sdl3::video::Window) {
    use crate::library::thumbs::{ICON, THUMB_SIZE};
    let mut pixels = ICON.to_vec();
    let side = THUMB_SIZE;
    match sdl3::surface::Surface::from_data(
        &mut pixels,
        side,
        side,
        side * 4,
        sdl3::pixels::PixelFormat::RGBA32,
    ) {
        Ok(surface) => {
            if !window.set_icon(&surface) {
                tracing::debug!("the desktop took no window icon");
            }
        }
        Err(error) => tracing::debug!("no window icon: {error}"),
    }
}
