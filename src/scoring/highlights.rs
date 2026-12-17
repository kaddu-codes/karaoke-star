//! One highlight per player for the results screen. SPEC section 7: the
//! best that applies, and not given to two players.
//!
//! "Most improved" compares with the player's last time on the song: the
//! caller adds it with `most_improved`.

use super::{NOTE_HIT, PERFECT_LINE, Score, Sheet};

/// A streak counts from this many hit notes in a row.
const MIN_STREAK: u32 = 5;
/// A long note is at least this long and hit this well.
const LONG_NOTE_S: f64 = 1.0;
const LONG_NOTE_HIT: f64 = 0.8;
/// The finish: the last few lines, sung at least this well.
const FINISH_LINES: usize = 3;
const FINISH_HIT: f64 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Highlight {
    AllGolden,
    /// Hit notes in a row.
    Streak(u32),
    /// The best line, as a share of it hit.
    BestLine(f64),
    /// The longest well-held note, in seconds.
    LongNote(f64),
    StrongFinish,
    /// Points more than last time.
    MostImproved(u32),
}

/// Improving by less than this is no highlight.
pub const MIN_IMPROVEMENT: u32 = 500;

impl Highlight {
    /// Its place in the order of preference.
    fn rank(self) -> usize {
        match self {
            Highlight::AllGolden => 0,
            Highlight::Streak(_) => 1,
            Highlight::BestLine(_) => 2,
            Highlight::LongNote(_) => 3,
            Highlight::StrongFinish => 4,
            Highlight::MostImproved(_) => 5,
        }
    }
}

/// Every highlight this performance earned, best first.
pub fn earned(sheet: &Sheet, score: &Score) -> Vec<Highlight> {
    let mut out = Vec::new();
    let scored: Vec<usize> = (0..sheet.notes.len())
        .filter(|&i| sheet.notes[i].weight > 0.0)
        .collect();
    let golden: Vec<usize> = scored
        .iter()
        .copied()
        .filter(|&i| sheet.notes[i].kind.is_golden())
        .collect();
    if !golden.is_empty() && golden.iter().all(|&i| score.fraction(sheet, i) >= NOTE_HIT) {
        out.push(Highlight::AllGolden);
    }

    let mut streak = 0;
    let mut longest = 0;
    for &i in &scored {
        if score.fraction(sheet, i) >= NOTE_HIT {
            streak += 1;
            longest = longest.max(streak);
        } else {
            streak = 0;
        }
    }
    if longest >= MIN_STREAK {
        out.push(Highlight::Streak(longest));
    }

    let lines: Vec<usize> = (0..sheet.lines.len())
        .filter(|&l| sheet.lines[l].counts)
        .collect();
    let best_line = lines
        .iter()
        .map(|&l| score.line_fraction(sheet, l))
        .fold(0.0, f64::max);
    if best_line >= PERFECT_LINE {
        out.push(Highlight::BestLine(best_line));
    }

    let long_note = scored
        .iter()
        .map(|&i| &sheet.notes[i])
        .zip(scored.iter().map(|&i| score.fraction(sheet, i)))
        .filter(|(n, f)| n.length_s() >= LONG_NOTE_S && *f >= LONG_NOTE_HIT)
        .map(|(n, _)| n.length_s())
        .fold(0.0, f64::max);
    if long_note > 0.0 {
        out.push(Highlight::LongNote(long_note));
    }

    if lines.len() > FINISH_LINES {
        let last = &lines[lines.len() - FINISH_LINES..];
        let finish = last
            .iter()
            .map(|&l| score.line_fraction(sheet, l))
            .sum::<f64>()
            / last.len() as f64;
        if finish >= FINISH_HIT {
            out.push(Highlight::StrongFinish);
        }
    }
    out
}

/// Adds "most improved" for the one player who improved most on their
/// last time, by at least `MIN_IMPROVEMENT`. `improved[i]`: player `i`'s
/// points up on last time, if they sang the song before.
pub fn most_improved(earned: &mut [Vec<Highlight>], improved: &[Option<u32>]) {
    let best = improved
        .iter()
        .enumerate()
        .filter_map(|(i, up)| up.map(|up| (i, up)))
        .filter(|&(_, up)| up >= MIN_IMPROVEMENT)
        .max_by_key(|&(i, up)| (up, std::cmp::Reverse(i)));
    if let Some((i, up)) = best
        && let Some(list) = earned.get_mut(i)
    {
        list.push(Highlight::MostImproved(up));
    }
}

/// One highlight each. Players choose in order of their scores, best
/// first, each taking the best one they earned that nobody took yet.
pub fn assign(earned: &[Vec<Highlight>], scores: &[u32]) -> Vec<Option<Highlight>> {
    let mut order: Vec<usize> = (0..earned.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(scores.get(i).copied().unwrap_or(0)));
    let mut taken: Vec<usize> = Vec::new();
    let mut out = vec![None; earned.len()];
    for player in order {
        if let Some(&pick) = earned[player].iter().find(|h| !taken.contains(&h.rank())) {
            taken.push(pick.rank());
            out[player] = Some(pick);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn most_improved_goes_to_one_player() {
        let mut earned = vec![vec![], vec![Highlight::AllGolden], vec![]];
        most_improved(&mut earned, &[Some(600), Some(900), Some(100)]);
        assert_eq!(
            earned[1],
            [Highlight::AllGolden, Highlight::MostImproved(900)]
        );
        assert!(earned[0].is_empty() && earned[2].is_empty());
        // The best scorer takes "all golden", so the other one gets nothing
        // and player 1 gets "most improved".
        let picked = assign(&earned, &[5000, 4000, 1000]);
        assert_eq!(picked[1], Some(Highlight::AllGolden));
        let mut small = vec![vec![]];
        most_improved(&mut small, &[Some(MIN_IMPROVEMENT - 1)]);
        assert!(small[0].is_empty());
    }
    use crate::scoring::{Difficulty, STEP_S};
    use crate::song;

    /// Five lines of two notes; the last note of the last line is golden
    /// and 1.5 s long.
    fn sheet() -> Sheet {
        let mut text = String::from("#TITLE:T\n#ARTIST:A\n#MP3:a.mp3\n#BPM:300\n#GAP:0\n");
        for line in 0..5 {
            let base = line * 60;
            text.push_str(&format!(": {base} 10 0 la\n"));
            let kind = if line == 4 { '*' } else { ':' };
            text.push_str(&format!("{kind} {} 30 2 la\n- {}\n", base + 12, base + 50));
        }
        text.push_str("E\n");
        let song = song::parse(text.as_bytes()).expect("parses").song;
        Sheet::new(&song, &song.voices[0])
    }

    /// Sings the notes `sung` says, perfectly; the rest not at all.
    fn score(sheet: &Sheet, sung: impl Fn(usize) -> bool) -> Score {
        let mut score = Score::new(sheet, Difficulty::Medium);
        for i in 0..1600 {
            let t = f64::from(i) * STEP_S + 0.003;
            if let Some(n) = sheet.note_at(t).filter(|&n| sung(n)) {
                score.add(sheet, t, Some(60.0 + sheet.notes[n].pitch as f32), true);
            }
        }
        score
    }

    #[test]
    fn a_perfect_singer_earns_everything() {
        let sheet = sheet();
        let got = earned(&sheet, &score(&sheet, |_| true));
        assert_eq!(got[0], Highlight::AllGolden);
        assert_eq!(got[1], Highlight::Streak(10));
        assert!(matches!(got[2], Highlight::BestLine(f) if f > 0.99));
        assert!(matches!(got[3], Highlight::LongNote(s) if (s - 1.5).abs() < 1e-9));
        assert_eq!(got[4], Highlight::StrongFinish);
    }

    #[test]
    fn a_missed_golden_note_and_a_broken_streak() {
        let sheet = sheet();
        // Everything but notes 3 and 9 (the golden one).
        let got = earned(&sheet, &score(&sheet, |n| n != 3 && n != 9));
        assert!(!got.contains(&Highlight::AllGolden));
        assert!(got.contains(&Highlight::Streak(5)));
    }

    #[test]
    fn nobody_gets_the_same_highlight() {
        let first = vec![Highlight::AllGolden, Highlight::Streak(20)];
        let second = vec![Highlight::AllGolden, Highlight::Streak(8)];
        let third = vec![Highlight::AllGolden];
        let got = assign(&[second.clone(), first.clone(), third], &[7000, 8000, 3000]);
        // The best score chooses first.
        assert_eq!(got[1], Some(Highlight::AllGolden));
        assert_eq!(got[0], Some(Highlight::Streak(8)));
        assert_eq!(got[2], None);
    }
}
