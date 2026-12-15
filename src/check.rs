//! `karaoke-star check <folder>`: parse every song below a folder and report
//! problems, one per line, then a summary. No window. SPEC section 4.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::library::files::{Lookup, find_file};
use crate::song::{self, Problem, Song};

/// What a check found, for the summary line.
#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub fine: usize,
    pub with_warnings: usize,
    pub skipped: usize,
    /// `.txt` files that aren't songs, such as a readme.
    pub other_text_files: usize,
    /// Playable songs whose `#VIDEO` isn't there. Counted rather than listed:
    /// a library without videos would otherwise flood the report.
    pub missing_videos: usize,
}

/// Checks every song below `folder` and prints the results. Returns the
/// summary so the caller can choose an exit code.
pub fn run(folder: &Path) -> Result<Summary> {
    if !folder.is_dir() {
        bail!("{} is not a folder", folder.display());
    }

    let mut text_files = Vec::new();
    find_text_files(folder, &mut text_files);
    text_files.sort();

    let mut summary = Summary::default();
    for path in &text_files {
        let shown = path
            .strip_prefix(folder)
            .unwrap_or(path)
            .display()
            .to_string();
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                println!("{shown}: error: could not read the file: {error}");
                summary.skipped += 1;
                continue;
            }
        };
        // An empty `Song.txt` next to `Song.mp3` is a song whose download
        // didn't finish: worth reporting. Any other empty `.txt` is ignored.
        if bytes.iter().all(u8::is_ascii_whitespace) && has_namesake(path) {
            println!("{shown}: error: the file is empty");
            summary.skipped += 1;
            continue;
        }
        if !song::looks_like_ultrastar(&bytes) {
            summary.other_text_files += 1;
            continue;
        }

        let song_folder = path.parent().unwrap_or(folder);
        let (errors, warnings) = match song::parse(&bytes) {
            Ok(parsed) => {
                let files = check_files(song_folder, &parsed.song);
                if files.video_missing && files.errors.is_empty() {
                    summary.missing_videos += 1;
                }
                let mut warnings = parsed.warnings;
                warnings.extend(files.warnings);
                (files.errors, warnings)
            }
            Err(rejected) => (rejected.errors, rejected.warnings),
        };

        for problem in &errors {
            print_problem(&shown, "error", problem);
        }
        for problem in &warnings {
            print_problem(&shown, "warning", problem);
        }
        if !errors.is_empty() {
            summary.skipped += 1;
        } else if !warnings.is_empty() {
            summary.with_warnings += 1;
        } else {
            summary.fine += 1;
        }
    }

    println!("{}", summary_line(&summary));
    Ok(summary)
}

pub fn summary_line(summary: &Summary) -> String {
    let songs = summary.fine + summary.with_warnings + summary.skipped;
    let mut line = format!(
        "{songs} {}: {} fine, {} with warnings, {} skipped.",
        plural(songs, "song", "songs"),
        summary.fine,
        summary.with_warnings,
        summary.skipped,
    );
    if summary.other_text_files > 0 {
        line.push_str(&format!(
            " {} other .txt {} ignored.",
            summary.other_text_files,
            plural(summary.other_text_files, "file", "files")
        ));
    }
    if summary.missing_videos > 0 {
        line.push_str(&format!(
            "\n{} {} a #VIDEO that is not there; {} will show the background instead.",
            summary.missing_videos,
            plural(summary.missing_videos, "song names", "songs name"),
            plural(summary.missing_videos, "it", "they"),
        ));
    }
    line
}

/// True if another file in the same folder has the same name before the
/// extension, as `Song.mp3` has for `Song.txt`.
fn has_namesake(path: &Path) -> bool {
    let (Some(folder), Some(stem)) = (path.parent(), path.file_stem()) else {
        return false;
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let other = entry.path();
        other != path && other.file_stem() == Some(stem)
    })
}

fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}

fn print_problem(file: &str, level: &str, problem: &Problem) {
    match problem.line {
        Some(line) => println!("{file}:{line}: {level}: {}", problem.message),
        None => println!("{file}: {level}: {}", problem.message),
    }
}

/// Every `.txt` file below `folder`, in any letter case. Symbolic links to
/// folders are not followed, so a loop of links can't trap the scan.
fn find_text_files(folder: &Path, found: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => {
            println!(
                "{}: warning: could not read the folder: {error}",
                folder.display()
            );
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            find_text_files(&path, found);
        } else if path.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
        {
            found.push(path);
        }
    }
}

/// What `check_files` found.
#[derive(Debug, Default)]
struct FileReport {
    errors: Vec<Problem>,
    warnings: Vec<Problem>,
    video_missing: bool,
}

/// Checks that the files a song names exist. Only a song without any sound is
/// an error; everything else is optional.
fn check_files(folder: &Path, song: &Song) -> FileReport {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut video_missing = false;

    let video = song
        .video
        .as_deref()
        .map(|name| (name, find_file(folder, name)));
    let video_found = matches!(video, Some((_, Lookup::Found(_))));

    match song.audio.as_deref() {
        Some(name) => match find_file(folder, name) {
            Lookup::Found(_) => {}
            lookup if video_found => warnings.push(Problem::file(format!(
                "audio {}; the video's sound will be used",
                describe_missing(name, &lookup)
            ))),
            lookup => errors.push(Problem::file(format!(
                "audio {}, and there is no video to take the sound from",
                describe_missing(name, &lookup)
            ))),
        },
        None if video_found => {}
        None => errors.push(Problem::file(
            "no #AUDIO or #MP3, and the video that should supply the sound was not found",
        )),
    }

    match &video {
        Some((name, lookup @ Lookup::Unsafe)) => {
            warnings.push(Problem::file(format!(
                "video {}",
                describe_missing(name, lookup)
            )));
        }
        Some((_, Lookup::Missing)) => video_missing = true,
        _ => {}
    }

    let optional = [
        ("vocals", &song.vocals),
        ("instrumental", &song.instrumental),
        ("cover", &song.cover),
        ("background", &song.background),
    ];
    for (what, name) in optional {
        let Some(name) = name else {
            continue;
        };
        let lookup = find_file(folder, name);
        if !matches!(lookup, Lookup::Found(_)) {
            warnings.push(Problem::file(format!(
                "{what} {}",
                describe_missing(name, &lookup)
            )));
        }
    }

    FileReport {
        errors,
        warnings,
        video_missing,
    }
}

fn describe_missing(name: &str, lookup: &Lookup) -> String {
    match lookup {
        Lookup::Unsafe => format!("{name:?} is outside the song folder; ignored"),
        _ => format!("file {name:?} not found"),
    }
}

/// Runs the check for `main`, turning the summary into an exit code:
/// 0 when every song can be played, 1 when some were skipped.
pub fn main(folder: &str) -> Result<std::process::ExitCode> {
    let summary = run(Path::new(folder)).with_context(|| format!("could not check {folder}"))?;
    Ok(if summary.skipped == 0 {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_wording() {
        let summary = Summary {
            fine: 3,
            with_warnings: 1,
            skipped: 0,
            other_text_files: 1,
            missing_videos: 0,
        };
        assert_eq!(
            summary_line(&summary),
            "4 songs: 3 fine, 1 with warnings, 0 skipped. 1 other .txt file ignored."
        );
        let summary = Summary {
            fine: 2,
            missing_videos: 2,
            ..Summary::default()
        };
        assert_eq!(
            summary_line(&summary),
            "2 songs: 2 fine, 0 with warnings, 0 skipped.\n\
             2 songs name a #VIDEO that is not there; they will show the background instead."
        );
    }

    /// A folder with the given empty files, removed afterwards.
    struct SongFolder(PathBuf);

    impl SongFolder {
        fn with_files(name: &str, files: &[&str]) -> Self {
            let path = std::env::temp_dir()
                .join(format!("karaoke-star-check-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp folder");
            for file in files {
                std::fs::write(path.join(file), b"").expect("write file");
            }
            SongFolder(path)
        }
    }

    impl Drop for SongFolder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn song_with(headers: &str) -> Song {
        let text = format!("#TITLE:T\n#ARTIST:A\n#BPM:300\n{headers}: 0 1 0 a\n");
        song::parse(text.as_bytes()).expect("parses").song
    }

    #[test]
    fn everything_present() {
        let dir = SongFolder::with_files("present", &["a.mp3", "v.mp4", "c.jpg"]);
        let report = check_files(
            &dir.0,
            &song_with("#MP3:A.MP3\n#VIDEO:v.mp4\n#COVER:c.jpg\n"),
        );
        assert!(report.errors.is_empty() && report.warnings.is_empty());
        assert!(!report.video_missing);
    }

    #[test]
    fn missing_audio_falls_back_to_the_video() {
        let dir = SongFolder::with_files("fallback", &["v.mp4"]);
        let report = check_files(&dir.0, &song_with("#MP3:a.mp3\n#VIDEO:v.mp4\n"));
        assert!(report.errors.is_empty());
        assert_eq!(report.warnings.len(), 1);
    }

    #[test]
    fn no_sound_at_all_is_an_error() {
        let dir = SongFolder::with_files("silent", &[]);
        let report = check_files(&dir.0, &song_with("#MP3:a.mp3\n#VIDEO:v.mp4\n"));
        assert_eq!(report.errors.len(), 1);
        assert!(report.video_missing);
    }

    #[test]
    fn missing_extras_are_warnings() {
        let dir = SongFolder::with_files("extras", &["a.mp3"]);
        let report = check_files(
            &dir.0,
            &song_with("#MP3:a.mp3\n#COVER:c.jpg\n#BACKGROUND:/abs/b.jpg\n"),
        );
        assert!(report.errors.is_empty());
        assert_eq!(report.warnings.len(), 2);
    }
}
