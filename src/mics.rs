//! `karaoke-star mics`: lists the microphones and shows what each one
//! hears, live, in the terminal. For finding out which mic is which (two
//! identical mics have the same name, SPEC section 6) and for checking
//! levels and pitch without starting a song. Ctrl+C ends it.

use std::io::Write as _;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use sdl3::event::Event;

use crate::audio::mic::{self, Heard, Mic, MicInfo};
use crate::audio::pitch::note_name;

/// How often the lines are redrawn.
const REFRESH: Duration = Duration::from_millis(100);
/// Width of the level bar.
const BAR: usize = 20;

pub fn run() -> Result<()> {
    crate::media::init()?;
    let sdl = sdl3::init().map_err(|e| anyhow!("could not start SDL: {e}"))?;
    let audio = sdl
        .audio()
        .map_err(|e| anyhow!("could not start SDL audio: {e}"))?;
    let mut events = sdl
        .event_pump()
        .map_err(|e| anyhow!("could not read SDL events: {e}"))?;
    println!("SDL audio driver: {}", audio.current_audio_driver());

    let origin = Instant::now();
    // Each with its number for `sing --mics`: its place in SDL's list.
    let mut mics: Vec<(usize, Mic)> = Vec::new();
    let found = mic::list(&audio);
    if found.is_empty() {
        println!("No microphones found. Plug one in: it will show up here.");
    }
    for (index, info) in found.iter().enumerate() {
        open(&audio, index + 1, info, origin, &mut mics);
    }
    println!(
        "Sing into one mic at a time to see which line is which. \
         `karaoke-star sing <song.txt> --mics 2,1` picks mics by these numbers. Ctrl+C ends.\n"
    );

    let mut heard: Vec<Heard> = Vec::new();
    let mut lines_drawn = 0;
    loop {
        for event in events.poll_iter() {
            match event {
                Event::Quit { .. } => {
                    println!();
                    return Ok(());
                }
                Event::AudioDeviceAdded {
                    which,
                    iscapture: true,
                    ..
                } if !mics.iter().any(|(_, m)| m.info.id == which) => {
                    let list = mic::list(&audio);
                    if let Some(index) = list.iter().position(|m| m.id == which) {
                        println!("\nplugged in: {}", list[index].name);
                        lines_drawn = 0;
                        open(&audio, index + 1, &list[index], origin, &mut mics);
                    }
                }
                Event::AudioDeviceRemoved {
                    which,
                    iscapture: true,
                    ..
                } => {
                    if let Some(index) = mics.iter().position(|(_, m)| m.info.id == which) {
                        let (_, gone) = mics.remove(index);
                        println!("\nunplugged: {}", gone.info.name);
                        lines_drawn = 0;
                    }
                }
                _ => {}
            }
        }

        // Move back up over the last drawing and draw again.
        if lines_drawn > 0 {
            print!("\x1b[{lines_drawn}A");
        }
        for (number, mic) in &mut mics {
            heard.clear();
            mic.take(&mut heard);
            let pitch = heard.iter().rev().find_map(|h| h.midi).map_or_else(
                || "  -  ".to_owned(),
                |m| format!("{:<4} {m:5.1}", note_name(m)),
            );
            let filled = ((mic.level() * 4.0).sqrt() * BAR as f32).round() as usize;
            let filled = filled.min(BAR);
            println!(
                "\x1b[2K {number}  {:<40} [{}{}]  {pitch}",
                truncate(&mic.info.name, 40),
                "#".repeat(filled),
                ".".repeat(BAR - filled),
            );
        }
        lines_drawn = mics.len();
        let _ = std::io::stdout().flush();
        std::thread::sleep(REFRESH);
    }
}

fn open(
    audio: &sdl3::AudioSubsystem,
    number: usize,
    info: &MicInfo,
    origin: Instant,
    mics: &mut Vec<(usize, Mic)>,
) {
    let note = if info.is_controller() {
        "  (a controller's mic: the game won't pick it by itself)"
    } else {
        ""
    };
    println!("  {number}: {}{note}", info.name);
    match Mic::open(audio, info, origin) {
        Ok(mic) => mics.push((number, mic)),
        Err(error) => println!("    can't record: {error:#}"),
    }
}

fn truncate(text: &str, width: usize) -> String {
    text.chars().take(width).collect()
}
