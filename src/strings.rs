//! All interface text in one place, so German can be added later.
//! SPEC section 8, "Settings".

pub const TOGETHER: &str = "Together";
pub const PAUSED: &str = "Paused";

/// The tag for a duet part without a singer's name in the file.
pub fn part(number: u8) -> String {
    format!("Part {number}")
}

pub const BACKGROUND_VIDEO: &str = "Background: video";
pub const BACKGROUND_PICTURE: &str = "Background: picture";
pub const BACKGROUND_PLAIN: &str = "Background: plain";
pub const VIDEO_BROKEN: &str = "This song's video can't be played.";

/// SPEC section 5: say which codec is missing and where to get it.
pub fn missing_codec(codec: &str) -> String {
    format!("This video needs the {codec} codec, which is missing. RPM Fusion's FFmpeg has it.")
}

/// A player's short name: P1 to P4.
pub fn player(slot: usize) -> String {
    format!("P{}", slot + 1)
}

pub fn mic_joined(slot: usize, name: &str) -> String {
    format!("{} joined: {name}", player(slot))
}

pub fn mic_lost(slot: usize, name: &str) -> String {
    format!("{}'s mic was unplugged: {name}", player(slot))
}

/// A player's name without a profile: the `sing` command.
pub fn player_name(slot: usize) -> String {
    format!("Player {}", slot + 1)
}

pub const DIFFICULTY_EASY: &str = "Easy";
pub const DIFFICULTY_MEDIUM: &str = "Medium";
pub const DIFFICULTY_HARD: &str = "Hard";

pub const WINNER_IS: &str = "And the winner is\u{2026}";
/// Alone, there is nobody to beat; personal bests come with profiles.
pub const WELL_SUNG: &str = "Well sung!";
pub const A_DRAW: &str = "A draw!";
pub const NO_WINNER: &str = "No winner this time";
/// Alone with 0 points: most likely a muted or quiet mic.
pub const NOTHING_HEARD: &str = "No singing was heard";

/// "Mika wins!", "Mika and Jo win!".
pub fn wins(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => format!("{one} wins!"),
        [rest @ .., last] => format!("{} and {last} win!", rest.join(", ")),
    }
}

pub fn won_by(points: &str, as_team: bool) -> String {
    if as_team {
        format!("Won by {points} as a team")
    } else {
        format!("Won by {points}")
    }
}

pub const ALL_GOLDEN: &str = "All golden notes hit";
pub fn streak(notes: u32) -> String {
    format!("Longest streak, {notes} notes")
}
pub fn best_line(percent: u32) -> String {
    format!("Best line, {percent}%")
}
pub fn long_note(seconds: f64) -> String {
    format!("Held a {seconds:.1} s note")
}
pub const STRONG_FINISH: &str = "Strongest finish";

pub const NOTES: &str = "Notes";
pub const GOLDEN_NOTES: &str = "Golden notes";
pub const PERFECT_LINES: &str = "Perfect lines";
pub fn of(hit: u32, total: u32) -> String {
    format!("{hit} of {total}")
}

pub const NEXT_SONG: &str = "Next song";
pub const SING_AGAIN: &str = "Sing again";
pub const SHOW_NOTE_LIST: &str = "Show note list";
pub const HIDE_NOTE_LIST: &str = "Hide note list";

// The song list (designs 02 and 03).
pub const SONGS: &str = "Songs";
pub const SEARCH_PLACEHOLDER: &str = "Title, artist, genre, year, language";
pub const CLEAR: &str = "Clear";
pub const FILTER_ALL: &str = "All";
pub const FILTER_DUETS: &str = "Duets";
pub const FILTER_VIDEO: &str = "With video";
pub const FILTER_FRESH: &str = "Not sung yet";
pub const GROUP_TITLE: &str = "Title";
pub const GROUP_ARTIST: &str = "Artist";
pub const GROUP_OTHER: &str = "Other";
pub const DUET: &str = "Duet";
pub const VIDEO: &str = "Video";
pub const NOT_SUNG_YET: &str = "Not sung yet";
pub const SURPRISE_ME: &str = "Surprise me";
pub const SING: &str = "Sing";
pub const SPACE: &str = "Space";
pub const DELETE: &str = "Delete";
pub const NO_MATCH: &str = "No songs match";
pub const LOOKING_FOR_SONGS: &str = "Looking for songs\u{2026}";
pub const HINT_SING: &str = "Sing";
pub const HINT_BACK: &str = "Back";
pub const HINT_SEARCH: &str = "Search";
pub const HINT_SURPRISE: &str = "Surprise me";
pub const HINT_FILTERS: &str = "Filters";
pub const HINT_LETTER: &str = "Previous or next letter";
pub const HINT_SETTINGS: &str = "Settings";
pub const HINT_TYPE: &str = "Type";
pub const HINT_DELETE: &str = "Delete";
pub const HINT_SPACE: &str = "Space";
pub const HINT_CLOSE_KEYBOARD: &str = "Close keyboard";

pub fn song_count(n: usize) -> String {
    if n == 1 {
        "1 song".to_owned()
    } else {
        format!("{n} songs")
    }
}

/// Where to put songs, when there are none.
pub fn no_songs(folders: &str) -> String {
    format!("No songs found in {folders}")
}

pub const NO_SONGS_HELP: &str = "Add a folder in Settings (Menu), Library and controls";

// Hint bars.
pub const HINT_SELECT: &str = "Select";
pub const HINT_ADJUST: &str = "Adjust";
pub const HINT_SECTION: &str = "Section";
pub const HINT_CLOSE: &str = "Close";
pub const HINT_MOVE: &str = "Move";

// The widget test screen (`karaoke-star widgets`). Titles and help follow
// design 08, so the screen looks like the settings it will become.
pub const WIDGETS_TITLE: &str = "Widgets";
pub const SECTION_LOOK: &str = "Look";
pub const SECTION_CONTROLS: &str = "Controls";
pub const RESET_SECTION: &str = "Reset section";
pub const CLOSE: &str = "Close";
pub const THEME: &str = "Theme";
pub const THEME_HELP: &str = "Changes the whole app";
pub const THEME_CLEAN: &str = "Clean";
pub const THEME_ARCADE: &str = "Arcade";
pub const SPARKLES: &str = "Sparkles";
pub const SPARKLES_HELP: &str = "Off also stops moving backgrounds";
pub const SPARKLES_FULL: &str = "Full";
pub const SPARKLES_SUBTLE: &str = "Subtle";
pub const SPARKLES_OFF: &str = "Off";
pub const TEXT_SIZE: &str = "Text and bars";
pub const TEXT_SIZE_HELP: &str = "Large is easier to read from a sofa";
pub const TEXT_NORMAL: &str = "Normal";
pub const TEXT_LARGE: &str = "Large";
pub const SYLLABLES: &str = "Syllables on the notes";
pub const SYLLABLES_HELP: &str = "Small words above each bar";
pub const SYMBOLS: &str = "Controller symbols";
pub const SYMBOLS_HELP: &str = "Auto: the last one used";
pub const SYMBOLS_AUTO: &str = "Auto";
pub const SYMBOLS_XBOX: &str = "Xbox";
pub const SYMBOLS_PLAYSTATION: &str = "PlayStation";
pub const SYMBOLS_NINTENDO: &str = "Nintendo";
pub const SYMBOLS_STEAM: &str = "Steam";
pub const SWAP_AB: &str = "Swap A and B";
pub const SWAP_AB_HELP: &str = "Confirm with the other button";
pub const MIC_DELAY: &str = "Mic delay";
pub const MIC_DELAY_HELP: &str = "Hold left or right: it keeps moving";
pub const LAST_BUTTON: &str = "Last button";
pub const LAST_BUTTON_HELP: &str = "Press anything to see what it does";
pub const NOTHING_YET: &str = "Nothing yet";
pub const KEYBOARD: &str = "Keyboard";
pub const HELD: &str = "held";

pub fn milliseconds(ms: i32) -> String {
    format!("{ms} ms")
}

/// What an action is called on the test screen.
pub fn action_name(action: crate::input::Action) -> &'static str {
    use crate::input::Action::*;
    match action {
        Confirm => "Confirm",
        Back => "Back",
        Search => "Search",
        Random => "Random",
        PreviousTab => "Previous tab",
        NextTab => "Next tab",
        PreviousLetter => "Previous letter",
        NextLetter => "Next letter",
        Pause => "Pause",
        Up => "Up",
        Down => "Down",
        Left => "Left",
        Right => "Right",
        Background => "Background",
        Erase => "Erase",
    }
}

/// Points with a thousands separator: 8,460.
pub fn points(points: u32) -> String {
    let digits = points.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

// The players screen (design 04) and profiles.
pub const WHO_SINGS: &str = "Who\u{2019}s singing?";
pub const GUEST: &str = "Guest";
pub const SITTING_OUT: &str = "Sitting out";
pub const SINGS: &str = "Sings";
pub const DIFFICULTY: &str = "Difficulty";
pub const BACK_TO_SONGS: &str = "Back to songs";
pub const START: &str = "Start";
pub const SCORE_NOT_SAVED: &str = "Score is not saved";
pub const MIC_IGNORED: &str = "Mic is ignored";
pub const FIRST_TIME: &str = "First time on this song";
pub const PLUG_IN_MIC: &str = "Plug in a mic to join";
pub const NO_MICS: &str = "No microphone found. Plug one in, or start to just watch.";
pub const HINT_CHANGE: &str = "Change";
pub const HINT_BACK_TO_SONGS: &str = "Back to songs";
pub const HINT_NEXT_PLAYER: &str = "Next player";
pub const HINT_START: &str = "Start";
pub const HINT_NEW_SINGER: &str = "New singer";
pub const NEW_SINGER: &str = "New singer";
pub const NAME_HELP: &str = "A name for the new singer";
pub const DONE: &str = "Done";
pub const CANCEL: &str = "Cancel";
pub const HINT_DONE: &str = "Done";
pub const HINT_CANCEL: &str = "Cancel";
pub const NAME_TAKEN: &str = "That name is taken";

pub fn mic_number(n: usize) -> String {
    format!("Mic {n}")
}

pub fn best_here(points: u32) -> String {
    format!("Best here: {}", self::points(points))
}

pub fn singers(n: usize) -> String {
    if n == 1 {
        "1 singer".to_owned()
    } else {
        format!("{n} singers")
    }
}

// Results with profiles.
pub const CHANGE_PLAYERS: &str = "Change players";
pub const PERSONAL_BEST: &str = "New personal best";
pub const SONG_RECORD: &str = "a new record for this song";
pub const NEW_SONG_RECORD: &str = "New record for this song!";
pub fn improved(points: &str) -> String {
    format!("Up {points} on last time")
}
/// "Won by 120, with a new record for this song".
pub fn with_record(won_by: &str) -> String {
    format!("{won_by}, with {SONG_RECORD}")
}

// The song list with scores.
/// "8,840 by Robin, Medium".
pub fn song_best(points: &str, name: &str, level: &str) -> String {
    format!("{points} by {name}, {level}")
}

// The pause menu (design 06).
pub const RESUME: &str = "Resume";
pub const RESTART_SONG: &str = "Restart song";
pub const QUIT_TO_SONGS: &str = "Quit to songs";
pub const BACKGROUND: &str = "Background";
pub const PICTURE: &str = "Picture";
pub const PLAIN: &str = "Plain";
pub const DIMMING: &str = "Dimming";
pub const ORIGINAL_SINGER: &str = "Original singer";
pub const LYRIC_TIMING: &str = "Lyric timing, this song only";
pub const HINT_RESUME: &str = "Resume";
pub const ASK_RESTART: &str = "Restart this song?";
pub const ASK_PLAYERS: &str = "Change players?";
pub const ASK_QUIT: &str = "Quit to songs?";
pub const RESTART: &str = "Restart";
pub const QUIT: &str = "Quit";
pub const SCORE_LOST: &str = "The score so far will be lost.";
pub const NO_SCORE_LOST: &str = "The song starts over.";

/// "1:34 of 3:48".
pub fn time_of(at_s: f64, total_s: f64) -> String {
    format!("{} of {}", clock(at_s), clock(total_s))
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn percent(value: i32) -> String {
    format!("{value}%")
}

/// Lyric timing: "As in file", "25 ms later", "50 ms earlier".
pub fn lyric_shift(ms: i32) -> String {
    match ms {
        0 => "As in file".to_owned(),
        ms if ms > 0 => format!("{ms} ms later"),
        ms => format!("{} ms earlier", -ms),
    }
}

pub fn controller_lost(name: &str) -> String {
    format!("Controller disconnected: {name}")
}

// Settings (design 08).
pub const SETTINGS: &str = "Settings";
pub const SECTION_VIDEO: &str = "Video";
pub const SECTION_SOUND: &str = "Sound";
pub const SECTION_SINGING: &str = "Singing";
pub const SECTION_LIBRARY: &str = "Library and controls";
pub const LIVE_PREVIEW: &str = "Live preview";
pub const BACKGROUND_HELP: &str = "Plain is easiest on slow computers";
pub const DIMMING_HELP: &str = "Makes lyrics easier to read";
pub const FULLSCREEN: &str = "Fullscreen";
pub const FULLSCREEN_HELP: &str = "F11 also switches it";
pub const MONITOR: &str = "Show on";
pub const MONITOR_HELP: &str = "The screen for the game";
pub const MONITOR_ANY: &str = "Any";
pub const OUTPUT: &str = "Output";
pub const OUTPUT_HELP: &str = "System follows your desktop";
pub const OUTPUT_SYSTEM: &str = "System";
pub const MUSIC: &str = "Music";
pub const ORIGINAL_SINGER_HELP: &str = "For songs with separate vocals";
pub const PREVIEW: &str = "Song preview";
pub const PREVIEW_HELP: &str = "Plays the selected song while you browse";
pub const PREVIEW_VOLUME: &str = "Preview volume";
pub const SCORING: &str = "Scoring";
pub const SCORING_HELP: &str = "Turn off to just sing";
pub const SCROLL_SPEED: &str = "Scroll speed";
pub const SCROLL_SPEED_HELP: &str = "How far ahead you see notes";
pub const SPEED_SLOW: &str = "Slow";
pub const SPEED_NORMAL: &str = "Normal";
pub const SPEED_FAST: &str = "Fast";
pub const GUEST_LEVEL: &str = "Difficulty for guests";
pub const GUEST_LEVEL_HELP: &str = "Saved singers keep their own";
pub const REMOVE: &str = "Remove";
pub const ADD_FOLDER: &str = "Add a song folder";
pub const ADD_FOLDER_HELP: &str = "Opens a folder window: pick one with the mouse";
pub const RESCAN: &str = "Look for new songs";
pub const RESCAN_HELP: &str = "Reads every song folder again";
pub const LOOK_AGAIN: &str = "Look again";
pub const ADD: &str = "Add";
pub const SWAP_AB_SETTING_HELP: &str = "Confirm and back trade places";
pub const HINT_REMOVE: &str = "Remove";
pub const NO_FOLDERS: &str = "No song folders yet";
pub const FOLDER_MISSING: &str = "This folder can't be found";
pub const PREVIEW_TITLE: &str = "Windows of Gold";
pub const PREVIEW_LYRIC_SUNG: &str = "Hold";
pub const PREVIEW_LYRIC: &str = " the night a little longer";
pub const PREVIEW_NEXT: &str = "Every window turns to gold";
pub const PREVIEW_SYLLABLES: [&str; 6] = ["Hold", "the", "night", "a", "lit", "tle"];
pub const THANKS_FOR_SINGING: &str = "Thanks for singing!";
pub const SCORING_IS_OFF: &str = "Scoring is off";

pub fn folder_songs(n: usize) -> String {
    match n {
        1 => "1 song".to_owned(),
        n => format!("{n} songs"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winners_are_named() {
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(wins(&names(&["Mika"])), "Mika wins!");
        assert_eq!(wins(&names(&["Mika", "Jo"])), "Mika and Jo win!");
        assert_eq!(wins(&names(&["A", "B", "C"])), "A, B and C win!");
    }

    #[test]
    fn points_have_thousands_separators() {
        assert_eq!(points(0), "0");
        assert_eq!(points(999), "999");
        assert_eq!(points(8460), "8,460");
        assert_eq!(points(10_000), "10,000");
        assert_eq!(points(1_234_567), "1,234,567");
    }
}
