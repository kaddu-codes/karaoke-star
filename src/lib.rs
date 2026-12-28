//! Karaoke Star as a library. `main.rs` is the program that uses it.
//!
//! The pure parts (song parsing, timing, lyrics, the note view, scoring,
//! themes and the clock) have no SDL or FFmpeg in them and are tested with `cargo test`.

pub mod app;
pub mod audio;
pub mod avatars;
pub mod check;
pub mod clock;
pub mod crown;
pub mod devshot;
pub mod game;
pub mod gpu;
pub mod input;
pub mod library;
pub mod media;
pub mod mics;
pub mod mictest;
pub mod palette;
pub mod play;
pub mod results_demo;
pub mod scoring;
pub mod screens;
pub mod search;
pub mod sing;
pub mod song;
pub mod sound;
pub mod store;
pub mod strings;
pub mod testsong;
pub mod theme;
pub mod tune;
pub mod ui;
pub mod visualiser;
pub mod widgets_demo;

/// The app's name, used for the window title. SPEC section 1.
pub const APP_NAME: &str = "Karaoke Star";
