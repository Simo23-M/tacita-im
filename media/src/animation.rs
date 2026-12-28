//! Pictures that move.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::Duration;

use gif::{ColorOutput, DecodeOptions, Encoder, MemoryLimit};
use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder as _, ImageDecoder as _};

use crate::still::{format, to_picture};
use crate::{Error, Format, Picture, Result, fit};

/// Most pixels in each moment. More could not be drawn in time.
const MAX_PIXELS: u32 = 4_000_000;

/// Faster ones are shown slowly, as every browser does.
const SHORTEST: Duration = Duration::from_millis(20);
const INSTEAD: Duration = Duration::from_millis(100);

/// The moments of a picture, one at a time: all together they could fill the memory.
///
/// A thread reads them, so that the next is ready when it is needed. It ends with this.
pub struct Frames(Receiver<(Picture, Duration)>);

impl Frames {
    /// Each at most `side` pixels long. Fails if the picture does not move.
    pub fn new(data: Arc<[u8]>, side: u32) -> Result<Self> {
        let unreadable = |_| Error::Unreadable;
        let format = format(&data)?;
        let data = Cursor::new(data);
        // One is waiting to be shown while the next is read.
        let (sender, frames) = sync_channel(1);
        match format {
            Format::Gif => {
                let decoder = GifDecoder::new(data).map_err(unreadable)?;
                check(decoder.dimensions())?;
                thread::spawn(move || read(decoder.into_frames(), side, &sender));
            }
            Format::Webp => {
                let decoder = WebPDecoder::new(data).map_err(unreadable)?;
                check(decoder.dimensions())?;
                if !decoder.has_animation() {
                    return Err(Error::Unreadable);
                }
                thread::spawn(move || read(decoder.into_frames(), side, &sender));
            }
            _ => return Err(Error::Unreadable),
        }
        Ok(Self(frames))
    }
}

/// A moment and how long it lasts. Ends at the first that cannot be read.
impl Iterator for Frames {
    type Item = (Picture, Duration);

    fn next(&mut self) -> Option<Self::Item> {
        self.0.recv().ok()
    }
}

fn read(frames: image::Frames, side: u32, sender: &SyncSender<(Picture, Duration)>) {
    for frame in frames.map_while(std::result::Result::ok) {
        let lasts = Duration::from(frame.delay());
        let lasts = if lasts < SHORTEST { INSTEAD } else { lasts };
        let image = frame.into_buffer();
        let (width, height) = fit(image.width(), image.height(), side);
        let image = if (width, height) == image.dimensions() {
            image
        } else {
            image::imageops::resize(&image, width, height, FilterType::Triangle)
        };
        if sender.send((to_picture(image), lasts)).is_err() {
            return; // Nobody is looking any more.
        }
    }
}

pub(crate) fn check((width, height): (u32, u32)) -> Result<()> {
    match width.checked_mul(height) {
        Some(1..=MAX_PIXELS) => Ok(()),
        _ => Err(Error::TooLarge),
    }
}

/// Makes a GIF of a PNG that moves. `None` if it does not.
pub(crate) fn png_to_gif(data: &[u8]) -> Result<Option<Vec<u8>>> {
    let unreadable = |_| Error::Unreadable;
    let decoder = PngDecoder::new(Cursor::new(data)).map_err(unreadable)?;
    if !decoder.is_apng().map_err(unreadable)? {
        return Ok(None);
    }
    check(decoder.dimensions())?;
    let mut data = Vec::new();
    let mut frames = 0;
    {
        let mut encoder = GifEncoder::new_with_speed(&mut data, 10);
        encoder.set_repeat(Repeat::Infinite).map_err(unreadable)?;
        let decoder = decoder.apng().map_err(unreadable)?;
        for frame in decoder.into_frames().map_while(std::result::Result::ok) {
            encoder.encode_frame(frame).map_err(unreadable)?;
            frames += 1;
        }
    }
    Ok((frames > 1).then_some(data))
}

/// Writes a GIF again with only what is needed to draw it. `None` if it does not move.
pub(crate) fn clean_gif(data: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::Indexed);
    let limit = std::num::NonZeroU64::new(u64::from(MAX_PIXELS) * 2);
    options.set_memory_limit(limit.map_or(MemoryLimit::Unlimited, MemoryLimit::Bytes));
    let mut decoder = options.read_info(data).map_err(|_| Error::Unreadable)?;
    check((decoder.width().into(), decoder.height().into()))?;
    let colours = decoder.global_palette().unwrap_or_default().to_vec();
    let mut clean = Vec::with_capacity(data.len());
    let mut frames = 0;
    {
        let (width, height) = (decoder.width(), decoder.height());
        let unwritable = |_| Error::Unreadable;
        let mut encoder = Encoder::new(&mut clean, width, height, &colours).map_err(unwritable)?;
        let repeat = decoder.repeat();
        encoder.set_repeat(repeat).map_err(unwritable)?;
        // One that ends too early is shown as far as it goes.
        while let Ok(Some(frame)) = decoder.read_next_frame() {
            encoder.write_frame(frame).map_err(unwritable)?;
            frames += 1;
        }
    }
    match frames {
        0 => Err(Error::Unreadable),
        1 => Ok(None),
        _ => Ok(Some(clean)),
    }
}
