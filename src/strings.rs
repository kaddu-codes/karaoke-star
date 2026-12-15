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
