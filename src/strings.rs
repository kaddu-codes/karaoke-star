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

/// A player's name until profiles exist (milestone 9).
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
