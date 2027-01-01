//! Voices and videos.

use image::{DynamicImage, RgbaImage};

use crate::{Error, Format, Prepared, Result, mp4, still};

/// How many bars show how loud a voice is over time.
pub const BARS: usize = 48;

/// Makes a voice just recorded ready to be sent. `levels` say how loud it was, from 0 to
/// 255, at regular intervals.
pub fn voice(data: Vec<u8>, levels: &[u8]) -> Result<Prepared> {
    let (format, data) = if is_opus(&data) {
        (Format::Ogg, data)
    } else {
        match mp4::clean(data)? {
            (data, false) => (Format::M4a, data),
            (_, true) => return Err(Error::Unreadable),
        }
    };
    Ok(Prepared {
        format,
        animated: false,
        reduced: false,
        width: 0,
        height: 0,
        data,
        preview: bars(levels),
    })
}

/// Whether a file is a video, and not a picture.
pub fn is_video(data: &[u8]) -> bool {
    mp4::is_mp4(data)
}

/// Makes a video ready to be sent. The system has read its size, and one of its moments:
/// `pixels`, with red, green, blue and alpha for each.
pub fn video(data: Vec<u8>, width: u32, height: u32, pixels: Vec<u8>) -> Result<Prepared> {
    let moment = RgbaImage::from_raw(width, height, pixels).ok_or(Error::Unreadable)?;
    let (data, true) = mp4::clean(data)? else {
        return Err(Error::Unreadable);
    };
    Ok(Prepared {
        format: Format::Mp4,
        animated: true,
        reduced: false,
        width,
        height,
        data,
        preview: still::preview(&DynamicImage::from(moment))?,
    })
}

/// The first packet of a recording in Opus begins with its name.
fn is_opus(data: &[u8]) -> bool {
    data.starts_with(b"OggS") && data.get(28..36) == Some(b"OpusHead")
}

/// The loudest level in the time of each bar.
fn bars(levels: &[u8]) -> Vec<u8> {
    if levels.is_empty() {
        return Vec::new();
    }
    let part = |bar: usize| {
        let start = bar * levels.len() / BARS;
        let end = ((bar + 1) * levels.len()).div_ceil(BARS);
        levels[start..end].iter().copied().max().unwrap_or(0)
    };
    (0..BARS).map(part).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_follow_the_voice() {
        assert!(bars(&[]).is_empty());
        assert_eq!(bars(&[7]), [7; BARS]);
        let long: Vec<u8> = (0..480).map(|at| (at / 10) as u8).collect();
        let expected: Vec<u8> = (0..BARS as u8).collect();
        assert_eq!(bars(&long), expected);
        // A sudden noise is seen.
        let sudden: Vec<u8> = (0..480).map(|at| u8::from(at % 10 == 5)).collect();
        assert_eq!(bars(&sudden), [1; BARS]);
        // A short one is stretched, and nothing is lost.
        let short = bars(&[1, 9, 2]);
        assert_eq!((short[0], short[24], short[47]), (1, 9, 2));
    }
}
