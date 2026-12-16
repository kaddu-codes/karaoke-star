//! Karaoke Star: start-up, argument parsing and main loop.

// On Windows a release build opens no console window beside the game (the
// test commands then print nothing; a debug build keeps the console).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use karaoke_star::{app, check, mics, play, results_demo, sing, testsong};

const USAGE: &str = "\
Usage:
  karaoke-star                          start the game: the song list
  karaoke-star add-folder <folder>      add a song folder (see settings.toml)
  karaoke-star check <folder>           check the songs in a folder and report problems
  karaoke-star sing <song.txt> [--mics 2,3] [--difficulty easy,hard]
                                        sing one song; every mic sings, or the ones
                                        numbered as in `karaoke-star mics`, first is P1.
                                        One difficulty for all, or one per player
  karaoke-star play <song.txt>          play a song's audio and log the clock (for testing)
  karaoke-star mics                     list the microphones and show what each one hears
  karaoke-star results-demo [1-4] [theme]  the results screen with made-up scores
  karaoke-star widgets                  a test screen for controllers and widgets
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
        ["sing", song, options @ ..] => {
            let options = match sing::parse_options(options) {
                Ok(options) => options,
                Err(problem) => {
                    eprintln!("{problem}\n\n{USAGE}");
                    return Ok(ExitCode::from(2));
                }
            };
            app::init_logging();
            sing::run(Path::new(song), &options).map(|()| ExitCode::SUCCESS)
        }
        ["play", song] => {
            app::init_logging();
            play::run(Path::new(song)).map(|()| ExitCode::SUCCESS)
        }
        ["results-demo", rest @ ..] => {
            let (rest, theme) = match rest {
                [n, theme] => (std::slice::from_ref(n), *theme),
                _ => (rest, "clean"),
            };
            let players = match rest {
                [] => 2,
                [n] => match n.parse::<usize>() {
                    Ok(n @ 1..=4) => n,
                    _ => {
                        eprintln!("results-demo wants 1 to 4 players\n\n{USAGE}");
                        return Ok(ExitCode::from(2));
                    }
                },
                _ => {
                    eprintln!("{USAGE}");
                    return Ok(ExitCode::from(2));
                }
            };
            app::init_logging();
            results_demo::run(players, theme).map(|()| ExitCode::SUCCESS)
        }
        ["add-folder", folder] => add_folder(folder).map(|()| ExitCode::SUCCESS),
        ["widgets"] => {
            app::init_logging();
            karaoke_star::widgets_demo::run().map(|()| ExitCode::SUCCESS)
        }
        ["mics"] => {
            app::init_logging();
            mics::run().map(|()| ExitCode::SUCCESS)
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
    karaoke_star::game::run(karaoke_star::game::Start::Songs)
}

fn add_folder(folder: &str) -> Result<()> {
    use karaoke_star::store::{Paths, settings::Settings};
    let path = Path::new(folder);
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if !path.is_dir() {
        anyhow::bail!("{} is not a folder", path.display());
    }
    let paths = Paths::find().ok_or_else(|| anyhow::anyhow!("no home folder for the settings"))?;
    let mut settings = Settings::load(&paths.settings);
    if settings.add_folder(path.clone()) {
        settings.save(&paths.settings)?;
        println!("added {}", path.display());
    } else {
        println!("{} is already a song folder", path.display());
    }
    println!("song folders, in {}:", paths.settings.display());
    for folder in &settings.song_folders {
        println!("  {}", folder.display());
    }
    Ok(())
}
