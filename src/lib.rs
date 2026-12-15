//! Karaoke Star as a library. `main.rs` is the program that uses it.
//!
//! The pure parts (song parsing and timing for now) have no SDL or FFmpeg in
//! them and are tested with `cargo test`.

pub mod check;
pub mod gpu;
pub mod library;
pub mod media;
pub mod song;

/// The app's name, used for the window title. SPEC section 1.
pub const APP_NAME: &str = "Karaoke Star";
