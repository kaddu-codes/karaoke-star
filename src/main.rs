//! Karaoke Star: start-up, argument parsing and main loop.

use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use karaoke_star::{app, check, play, sing, testsong};

const USAGE: &str = "\
Usage:
  karaoke-star                          start the game (for now: sings the test song)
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

/// The game. Until the song list exists (milestone 8), it sings the
/// generated test song, so a plain `cargo run` shows something useful.
fn run_game() -> Result<()> {
    let song = testsong::ensure_in_cache()?;
    sing::run(&song)
}
