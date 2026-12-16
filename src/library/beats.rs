//! Finds every song's beats and loudness once, after the folders have been
//! looked through, and keeps them in the database: the menus then pulse to
//! a song from its first second, and songs play equally loud. Runs on the library thread, one song at a time,
//! resting while a song is sung.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Result;
use tracing::{debug, warn};

use crate::audio::beats::{Rises, track};
use crate::audio::loudness::{Loudness, Meter};
use crate::media::audio::AudioDecoder;

/// Set while a song is sung: the analysis waits, leaving the machine to
/// the singing.
pub static RESTING: AtomicBool = AtomicBool::new(false);

/// A song's beats, in seconds of its audio. Empty: no clear beat.
pub type Beats = Arc<[f32]>;

/// What is found in an audio file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Analysis {
    pub beats: Beats,
    /// `None`: silent, or it wouldn't decode.
    pub loudness: Option<Loudness>,
}

/// The beats and loudness of the audio file at `path`. Decodes it all,
/// keeping only the measurements, not the sound.
pub fn analyse(path: &Path) -> Result<Analysis> {
    let mut decoder = AudioDecoder::open(path)?;
    let mut rises = Rises::new(0);
    let mut meter = Meter::new();
    let mut all = Vec::new();
    let mut samples = Vec::new();
    loop {
        samples.clear();
        let more = decoder.read(&mut samples)?;
        rises.push(&samples, &mut all);
        meter.push(&samples);
        if !more {
            break;
        }
        while RESTING.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    Ok(Analysis {
        beats: track(&all).into(),
        loudness: meter.finish(),
    })
}

/// The audio files still to analyse: those without beats, or changed since.
/// `known`: the files with beats and the size and change time they had.
pub fn still_to_do(
    audio: &[PathBuf],
    known: &std::collections::HashMap<PathBuf, (u64, i64)>,
    stamp: impl Fn(&Path) -> Option<(u64, i64)>,
) -> Vec<(PathBuf, (u64, i64))> {
    let mut out: Vec<(PathBuf, (u64, i64))> = Vec::new();
    for path in audio {
        let Some(now) = stamp(path) else { continue };
        if known.get(path) != Some(&now) && !out.iter().any(|(p, _)| p == path) {
            out.push((path.clone(), now));
        }
    }
    out
}

/// Analyses one file, logging a failure: a file that won't decode gets no
/// beats or loudness, and isn't tried again until it changes.
pub fn analyse_or_none(path: &Path) -> Analysis {
    let started = std::time::Instant::now();
    match analyse(path) {
        Ok(found) => {
            debug!(
                "{}: {} beats, {:.1} LUFS, in {:.1} s",
                path.display(),
                found.beats.len(),
                found.loudness.map_or(f32::NEG_INFINITY, |l| l.lufs),
                started.elapsed().as_secs_f64()
            );
            found
        }
        Err(error) => {
            warn!("could not analyse {}: {error:#}", path.display());
            Analysis::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn only_new_and_changed_files_are_analysed() {
        let a = PathBuf::from("/a.mp3");
        let b = PathBuf::from("/b.mp3");
        let c = PathBuf::from("/c.mp3");
        let known = HashMap::from([(a.clone(), (1, 1)), (b.clone(), (2, 2))]);
        let stamp = |p: &Path| match p.to_str() {
            Some("/a.mp3") => Some((1, 1)),
            Some("/b.mp3") => Some((2, 3)),
            Some("/c.mp3") => Some((4, 4)),
            _ => None,
        };
        let todo = still_to_do(&[a, b.clone(), c.clone(), c.clone()], &known, stamp);
        assert_eq!(todo, vec![(b, (2, 3)), (c, (4, 4))]);
    }
}
