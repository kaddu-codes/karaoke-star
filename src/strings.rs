//! All interface text in one place, so German can be added later.
//! SPEC section 8, "Settings".

pub const TOGETHER: &str = "Together";
pub const PAUSED: &str = "Paused";

/// The tag for a duet part without a singer's name in the file.
pub fn part(number: u8) -> String {
    format!("Part {number}")
}
