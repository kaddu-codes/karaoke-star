//! Karaoke Star as a library. `main.rs` is the program that uses it.
//!
//! The pure parts (song parsing, timing and the clock for now) have no SDL or
//! FFmpeg in them and are tested with `cargo test`.

pub mod app;
pub mod audio;
pub mod check;
pub mod clock;
pub mod gpu;
pub mod library;
pub mod media;
pub mod play;
pub mod song;
pub mod testsong;

/// The app's name, used for the window title. SPEC section 1.
pub const APP_NAME: &str = "Karaoke Star";
