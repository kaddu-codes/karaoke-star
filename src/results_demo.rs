//! `karaoke-star results-demo [players]`: the results screen with made-up
//! scores, no song and no mics. For trying the screen's look and buttons
//! without singing a whole song.

use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use sdl3::event::Event;

use crate::app;
use crate::gpu::draw::DrawList;
use crate::gpu::text::Text;
use crate::input::Input;
use crate::library::thumbs::{Picture, Thumbs};
use crate::scoring::highlights::Highlight;
use crate::scoring::{Difficulty, Outcome};
use crate::screens::covers::Covers;
use crate::screens::results::{PlayerInfo, ResultsInfo, ResultsNext, ResultsScreen};
use crate::screens::sing::{PlayerResult, Results};
use crate::theme::{Rgba, Theme};

/// Made-up results for `players` singers, like the design's.
pub fn sample(players: usize) -> Results {
    let made_up = [
        (
            8460,
            Difficulty::Medium,
            Some(Highlight::AllGolden),
            (148, 171, 12, 12, 16, 20),
        ),
        (
            8340,
            Difficulty::Hard,
            Some(Highlight::Streak(31)),
            (152, 175, 10, 12, 16, 20),
        ),
        (
            7910,
            Difficulty::Hard,
            Some(Highlight::BestLine(0.98)),
            (141, 171, 10, 12, 15, 20),
        ),
        (
            6480,
            Difficulty::Easy,
            Some(Highlight::StrongFinish),
            (118, 175, 8, 12, 12, 20),
        ),
    ];
    let players = made_up
        .iter()
        .take(players.clamp(1, 4))
        .enumerate()
        .map(|(slot, &(total, difficulty, highlight, counts))| {
            let (notes_hit, notes_total, golden_hit, golden_total, lines_perfect, lines_total) =
                counts;
            let total_f = f64::from(total);
            PlayerResult {
                slot,
                voice: 0,
                difficulty,
                earned: highlight.into_iter().collect(),
                highlight,
                outcome: Outcome {
                    total,
                    note_points: total_f * 0.7,
                    golden_points: total_f * 0.2,
                    line_points: total_f * 0.1,
                    notes_hit,
                    notes_total,
                    golden_hit,
                    golden_total,
                    lines_perfect,
                    lines_total,
                },
            }
        })
        .collect();
    Results {
        players,
        teams: None,
    }
}

/// Made-up singers: the first sets a personal best and the song record.
fn info(players: usize) -> ResultsInfo {
    let names = ["Mika", "Jo", "Lena", ""];
    ResultsInfo {
        scoring_off: false,
        players: (0..players.clamp(1, 4))
            .map(|i| PlayerInfo {
                can_save: i == 1,
                name: names[i].to_owned(),
                picture: Some(if i == 3 {
                    Picture::Guest
                } else {
                    Picture::Avatar(i)
                }),
                personal_best: i == 0,
            })
            .collect(),
        song_record: true,
        can_change_players: true,
    }
}

/// `theme`: "clean" (the default), "arcade" or "jukebox".
pub fn run(players: usize, theme: &str) -> Result<()> {
    let make = match theme {
        "arcade" => Theme::arcade,
        "jukebox" => Theme::jukebox,
        _ => Theme::clean,
    };
    let theme = make();
    let family = theme.font.clone();
    let fonts = std::thread::Builder::new()
        .name("font loader".into())
        .spawn(move || Text::load(&family))
        .context("could not start the font loader")?;
    let mut app = app::open(Some("Results"))?;
    app.gpu.clear(&app.window, theme.ui.ground)?;
    let mut input = Input::new(&app.sdl);
    let mut text = fonts
        .join()
        .map_err(|_| anyhow!("the font loader stopped unexpectedly"))?;
    let mut covers = Covers::new(Thumbs::new(None));
    let mut screen = ResultsScreen::new(theme, sample(players), info(players), &mut text);
    let mut last_frame = Instant::now();
    let mut shot = crate::devshot::DevShot::from_env();
    loop {
        let mut presses = Vec::new();
        if let Some(shot) = &mut shot {
            presses.extend(shot.presses(Instant::now()));
        }
        for event in app.events.poll_iter() {
            if matches!(event, Event::Quit { .. }) {
                return Ok(());
            }
            presses.extend(input.handle(&event));
        }
        presses.extend(input.repeats());
        let now = Instant::now();
        let dt = (now - last_frame).as_secs_f64();
        last_frame = now;
        // The demo saves nothing: a guest's name is just shown.
        if let Some(save) = screen.take_save() {
            screen.saved(save.player, &save.name, Picture::Avatar(0), &mut text);
        }
        match screen.update(&presses, ("", false), dt) {
            ResultsNext::Stay => {}
            ResultsNext::NextSong | ResultsNext::ChangePlayers => return Ok(()),
            // Again from the start, to watch the count once more.
            ResultsNext::SingAgain => {
                screen = ResultsScreen::new(make(), sample(players), info(players), &mut text);
            }
        }
        let (width, height) = app.window.size_in_pixels();
        let mut list = DrawList::new(width, height, Rgba::TRANSPARENT);
        text.begin_frame();
        covers.begin_frame();
        screen.draw(&mut list, &mut text, input.symbols(), &mut covers);
        if let Some(shot) = &shot
            && shot.ready(Instant::now())
        {
            let (w, h, rgb) = app.gpu.capture(&app.window, &list, text.take_uploads())?;
            return shot.save(w, h, &rgb);
        }
        app.gpu.render(&app.window, &list, text.take_uploads())?;
    }
}
