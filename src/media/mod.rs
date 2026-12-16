//! FFmpeg: audio and video decoding, and background pictures.
//!
//! `init` starts FFmpeg, logs its version and checks that the codecs most
//! songs need are present.

pub mod audio;
pub mod color;
pub mod picture;
pub mod video;

use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Result;
use ffmpeg_next as ffmpeg;
use ffmpeg_next::codec::Id;
use tracing::{info, warn};

/// Codecs that most UltraStar songs use. Fedora's own FFmpeg leaves out H.264
/// and AAC (SPEC section 2).
const WANTED_DECODERS: &[(Id, &str)] = &[
    (Id::MP3, "MP3"),
    (Id::AAC, "AAC"),
    (Id::VORBIS, "Vorbis"),
    (Id::OPUS, "Opus"),
    (Id::FLAC, "FLAC"),
    (Id::H264, "H.264"),
    (Id::HEVC, "H.265"),
    (Id::VP9, "VP9"),
    (Id::MPEG4, "MPEG-4"),
];

/// Starts FFmpeg and reports what it can decode. A missing codec only warns.
pub fn init() -> Result<()> {
    ffmpeg::init()?;
    // FFmpeg's own warnings, such as "Could not update timestamps for
    // skipped samples" at the start of many MP3s, are harmless and flood
    // the console when the library is analysed. Its errors still show;
    // ours are reported through `Result`.
    ffmpeg::util::log::set_level(ffmpeg::util::log::Level::Error);
    info!(
        "FFmpeg linked: libavcodec {}, libavformat {}, libavutil {}",
        format_av_version(ffmpeg::codec::version()),
        format_av_version(ffmpeg::format::version()),
        format_av_version(ffmpeg::util::version()),
    );

    let missing = missing_decoders(|id| ffmpeg::decoder::find(id).is_some());
    if missing.is_empty() {
        info!("FFmpeg decoders: all common audio and video codecs present");
    } else {
        warn!(
            "FFmpeg cannot decode {}. Songs that use them will play without \
             video or sound. The full FFmpeg from RPM Fusion has them.",
            missing.join(", ")
        );
    }
    Ok(())
}

/// Names of the wanted decoders for which `is_present` is false.
fn missing_decoders(is_present: impl Fn(Id) -> bool) -> Vec<&'static str> {
    WANTED_DECODERS
        .iter()
        .filter(|(id, _)| !is_present(*id))
        .map(|(_, name)| *name)
        .collect()
}

/// A readable name for a codec: ours for the common ones ("H.264"),
/// FFmpeg's for the rest.
pub fn codec_name(id: Id) -> String {
    WANTED_DECODERS
        .iter()
        .find(|(wanted, _)| *wanted == id)
        .map_or_else(|| id.name().to_uppercase(), |(_, name)| (*name).to_owned())
}

/// A new number for each video frame and picture, so the GPU can tell
/// whether what it has uploaded is still current.
pub fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// FFmpeg packs versions as `major << 16 | minor << 8 | micro`.
fn format_av_version(packed: u32) -> String {
    format!(
        "{}.{}.{}",
        packed >> 16,
        (packed >> 8) & 0xff,
        packed & 0xff
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_packed_version() {
        assert_eq!(format_av_version((62 << 16) | (28 << 8) | 104), "62.28.104");
    }

    #[test]
    fn lists_only_missing_decoders() {
        let missing = missing_decoders(|id| id != Id::H264 && id != Id::AAC);
        assert_eq!(missing, vec!["AAC", "H.264"]);
    }
}
