//! Pictures and recordings: making them small and clean before sending, and reading the
//! pictures that arrive.
//! See ADR 0024.
//!
//! - What leaves the device is written again from the pixels, so that nothing hidden goes
//!   with it: where a photo was taken, when, or with which phone.
//! - What arrives may come from anyone. It is read here, in Rust, and not by the decoders
//!   of the system, where a mistake can let someone in.
//! - Many more formats can be chosen than can arrive: all become one of a few.

mod animation;
mod chosen;
mod colours;
mod mp4;
mod psd;
mod raw;
mod recording;
mod still;
mod webp;

pub use animation::Frames;
pub use recording::{BARS, is_video, video, voice};
pub use still::{
    avatar, avatar_pixels, prepare, prepare_pixels, sticker, sticker_pixels, view, wallpaper,
    wallpaper_pixels,
};

/// Longest side of a photo that is sent with [`Size::Usual`], in pixels.
pub const PHOTO_SIDE: u32 = 2048;
/// The same for a sticker.
pub const STICKER_SIDE: u32 = 512;
/// The same for what is shown before a file arrives.
pub const PREVIEW_SIDE: u32 = 160;
/// Largest preview, in bytes: the same as in `tacita_core::media`.
pub const MAX_PREVIEW: usize = 16 * 1024;

/// Both sides of the picture of a person, in pixels.
pub const AVATAR_SIDE: u32 = 256;
/// The largest, in bytes: the same as `MAX_PICTURE` in `tacita_core::content`.
pub const MAX_AVATAR: usize = 24 * 1024;

/// Longest side of a photo behind the messages of a chat, in pixels.
pub const WALLPAPER_SIDE: u32 = 1920;
/// The largest, in bytes: the same as in `tacita_core::client::wallpaper`.
pub const MAX_WALLPAPER: usize = 1024 * 1024;

/// Most pixels in a photo of this device's owner. It has to fit in memory.
const MAX_OWN: u64 = 64_000_000;
/// Most pixels in a picture from someone else, and so in one that is sent.
const MAX_THEIRS: u64 = 16_000_000;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not a picture that can be read")]
    Unreadable,
    #[error("the picture is too large")]
    TooLarge,
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Jpeg,
    Png,
    Gif,
    Webp,
    Mp4,
    /// MP4 with sound alone.
    M4a,
    /// Opus.
    Ogg,
}

/// How much of a photo to send.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    /// Enough for a screen: at most [`PHOTO_SIDE`] pixels long.
    Usual,
    /// Every pixel, or as many as the others can read.
    Full,
}

/// Ready to be sent.
#[derive(Clone, PartialEq, Eq)]
pub struct Prepared {
    pub format: Format,
    /// Whether it moves.
    pub animated: bool,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    /// Whether it was a photo with more pixels than this.
    pub reduced: bool,
    /// The first moment, as a small JPEG. For a voice, how loud each [`BARS`] is.
    pub preview: Vec<u8>,
}

/// Ready to be shown: four bytes for each pixel, red, green, blue and alpha, with the
/// colours already multiplied by alpha.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Sides that fit in a square, with the same proportions.
fn fit(width: u32, height: u32, side: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    if longest <= side {
        return (width, height);
    }
    let scale = |length: u32| {
        let scaled = u64::from(length) * u64::from(side) / u64::from(longest);
        u32::try_from(scaled).unwrap_or(side).max(1)
    };
    (scale(width), scale(height))
}
