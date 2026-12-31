//! Pictures that do not move, and the first moment of those that do.

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{
    DynamicImage, GrayAlphaImage, GrayImage, ImageDecoder as _, ImageEncoder as _, ImageFormat,
    ImageReader, Limits, Rgb, RgbImage, RgbaImage,
};
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::{
    AVATAR_SIDE, Error, Format, MAX_AVATAR, MAX_PREVIEW, MAX_THEIRS, MAX_WALLPAPER, PHOTO_SIDE,
    PREVIEW_SIDE, Picture, Prepared, Result, STICKER_SIDE, Size, WALLPAPER_SIDE, animation, chosen,
    fit, webp,
};

/// Makes a picture chosen by this device's owner ready to be sent. One that moves stays
/// as it is, without what is hidden in it. Any other becomes a JPEG of this size.
pub fn prepare(data: &[u8], size: Size) -> Result<Prepared> {
    if let Some(prepared) = prepare_animation(data)? {
        return Ok(prepared);
    }
    photo(chosen::read(data)?, size)
}

/// The same from pixels, for the formats that only the system can read. Red, green, blue
/// and alpha for each pixel, not multiplied.
pub fn prepare_pixels(width: u32, height: u32, pixels: Vec<u8>, size: Size) -> Result<Prepared> {
    photo(from_samples(width, height, 4, pixels)?, size)
}

/// Makes a sticker, which can be transparent and can move.
pub fn sticker(data: &[u8]) -> Result<Prepared> {
    if let Some(prepared) = prepare_animation(data)? {
        return Ok(prepared);
    }
    still_sticker(chosen::read(data)?)
}

/// The same as [`prepare_pixels`] for a sticker.
pub fn sticker_pixels(width: u32, height: u32, pixels: Vec<u8>) -> Result<Prepared> {
    still_sticker(from_samples(width, height, 4, pixels)?)
}

/// Makes the picture of a person: the middle of what was chosen, as a small square JPEG. Of
/// one that moves, the first moment.
pub fn avatar(data: &[u8]) -> Result<Prepared> {
    square(chosen::read(data)?)
}

/// The same as [`prepare_pixels`] for the picture of a person.
pub fn avatar_pixels(width: u32, height: u32, pixels: Vec<u8>) -> Result<Prepared> {
    square(from_samples(width, height, 4, pixels)?)
}

fn square(image: DynamicImage) -> Result<Prepared> {
    let (width, height) = (image.width(), image.height());
    let side = width.min(height);
    let image = image.crop_imm((width - side) / 2, (height - side) / 2, side, side);
    let image = on_white(shrink(image, AVATAR_SIDE));
    Ok(Prepared {
        format: Format::Jpeg,
        animated: false,
        width: image.width(),
        height: image.height(),
        reduced: false,
        data: jpeg_within(&image, &[85, 70, 50, 30, 10], MAX_AVATAR)?.ok_or(Error::TooLarge)?,
        preview: Vec::new(),
    })
}

/// Makes a photo to keep behind the messages of a chat, as a JPEG with nothing hidden in it. Of
/// one that moves, the first moment.
pub fn wallpaper(data: &[u8]) -> Result<Prepared> {
    behind(chosen::read(data)?)
}

/// The same as [`prepare_pixels`] for [`wallpaper`].
pub fn wallpaper_pixels(width: u32, height: u32, pixels: Vec<u8>) -> Result<Prepared> {
    behind(from_samples(width, height, 4, pixels)?)
}

fn behind(image: DynamicImage) -> Result<Prepared> {
    let image = on_white(shrink(image, WALLPAPER_SIDE));
    Ok(Prepared {
        format: Format::Jpeg,
        animated: false,
        width: image.width(),
        height: image.height(),
        reduced: false,
        data: jpeg_within(&image, &[82, 65, 45, 25, 10], MAX_WALLPAPER)?.ok_or(Error::TooLarge)?,
        preview: Vec::new(),
    })
}

fn still_sticker(image: DynamicImage) -> Result<Prepared> {
    let image = shrink(image, STICKER_SIDE).into_rgba8();
    let mut data = Vec::new();
    let (width, height) = image.dimensions();
    let kind = image::ExtendedColorType::Rgba8;
    WebPEncoder::new_lossless(&mut data)
        .write_image(&image, width, height, kind)
        .map_err(|_| Error::Unreadable)?;
    Ok(Prepared {
        format: Format::Webp,
        animated: false,
        width,
        height,
        reduced: false,
        data,
        preview: preview(&DynamicImage::from(image))?,
    })
}

/// Reads a picture, at most `side` pixels long. Of one that moves, the first moment.
pub fn view(data: &[u8], side: u32) -> Result<Picture> {
    let image = shrink(read(data, MAX_THEIRS)?, side);
    Ok(to_picture(image.into_rgba8()))
}

fn prepare_animation(data: &[u8]) -> Result<Option<Prepared>> {
    let Ok(format) = format(data) else {
        return Ok(None); // None of the others is sent as it is.
    };
    let (format, clean) = match format {
        Format::Gif => (Format::Gif, animation::clean_gif(data)?),
        Format::Webp => (Format::Webp, webp::clean(data)?),
        // Few apps know that these can move too.
        Format::Png => (Format::Gif, animation::png_to_gif(data)?),
        _ => (Format::Jpeg, None),
    };
    let Some(data) = clean else {
        return Ok(None);
    };
    // The same limits as whoever receives it.
    let first = read(&data, MAX_THEIRS)?;
    animation::check((first.width(), first.height()))?;
    Ok(Some(Prepared {
        format,
        animated: true,
        width: first.width(),
        height: first.height(),
        reduced: false,
        preview: preview(&first)?,
        data,
    }))
}

fn photo(image: DynamicImage, size: Size) -> Result<Prepared> {
    let before = (image.width(), image.height());
    // What few pixels lose is not worth the bytes. Whoever asks for all of them wants more.
    let (side, quality) = match size {
        Size::Usual => (PHOTO_SIDE, 82),
        Size::Full => (longest_readable(before), 92),
    };
    let image = on_white(shrink(image, side));
    Ok(Prepared {
        format: Format::Jpeg,
        animated: false,
        width: image.width(),
        height: image.height(),
        reduced: image.dimensions() != before,
        data: jpeg(&image, quality)?,
        preview: preview(&DynamicImage::from(image))?,
    })
}

/// The longest side that a picture with these proportions can have, for those who receive it.
fn longest_readable((width, height): (u32, u32)) -> u32 {
    let longest = width.max(height);
    let pixels = u64::from(width) * u64::from(height);
    let side = if pixels > MAX_THEIRS {
        let scale = (MAX_THEIRS as f64 / pixels as f64).sqrt();
        (f64::from(longest) * scale) as u32
    } else {
        longest
    };
    // A JPEG has two bytes for each side.
    side.min(u16::MAX.into())
}

pub(crate) fn preview(image: &DynamicImage) -> Result<Vec<u8>> {
    let (width, height) = fit(image.width(), image.height(), PREVIEW_SIDE);
    let small = on_white(image.thumbnail_exact(width, height));
    Ok(jpeg_within(&small, &[50, 25, 10], MAX_PREVIEW)?.unwrap_or_default())
}

/// The first quality that takes no more than `max` bytes. Almost always it is the first.
fn jpeg_within(image: &RgbImage, qualities: &[u8], max: usize) -> Result<Option<Vec<u8>>> {
    for &quality in qualities {
        let data = jpeg(image, quality)?;
        if data.len() <= max {
            return Ok(Some(data));
        }
    }
    Ok(None)
}

fn jpeg(image: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    JpegEncoder::new_with_quality(&mut data, quality)
        .encode_image(image)
        .map_err(|_| Error::Unreadable)?;
    Ok(data)
}

/// A picture from its bytes: grey or red, green and blue, with or without alpha.
pub(crate) fn from_samples(
    width: u32,
    height: u32,
    channels: u32,
    samples: Vec<u8>,
) -> Result<DynamicImage> {
    let image = match channels {
        1 => GrayImage::from_raw(width, height, samples).map(DynamicImage::from),
        2 => GrayAlphaImage::from_raw(width, height, samples).map(DynamicImage::from),
        3 => RgbImage::from_raw(width, height, samples).map(DynamicImage::from),
        4 => RgbaImage::from_raw(width, height, samples).map(DynamicImage::from),
        _ => None,
    };
    image.ok_or(Error::Unreadable)
}

/// JPEG has no transparency.
fn on_white(image: DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }
    let image = image.into_rgba8();
    RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [red, green, blue, alpha] = image.get_pixel(x, y).0;
        Rgb([red, green, blue].map(|colour| over(colour, alpha) + (255 - alpha)))
    })
}

/// A colour as strong as its alpha.
fn over(colour: u8, alpha: u8) -> u8 {
    let product = u16::from(colour) * u16::from(alpha);
    // At most 255, because both are.
    ((product + 127) / 255) as u8
}

fn shrink(image: DynamicImage, side: u32) -> DynamicImage {
    let (width, height) = fit(image.width(), image.height(), side);
    if (width, height) == (image.width(), image.height()) {
        return image;
    }
    // Averages a photo far larger than needed, then draws it well.
    let near = (width * 2, height * 2);
    let image = if image.width() > near.0 && image.height() > near.1 {
        image.thumbnail_exact(near.0, near.1)
    } else {
        image
    };
    image.resize_exact(width, height, FilterType::CatmullRom)
}

pub(crate) fn to_picture(mut image: RgbaImage) -> Picture {
    for pixel in image.pixels_mut() {
        let [red, green, blue, alpha] = pixel.0;
        if alpha < 255 {
            let [red, green, blue] = [red, green, blue].map(|colour| over(colour, alpha));
            pixel.0 = [red, green, blue, alpha];
        }
    }
    Picture {
        width: image.width(),
        height: image.height(),
        pixels: image.into_raw(),
    }
}

/// Whatever the name of the file or the sender say.
pub(crate) fn format(data: &[u8]) -> Result<Format> {
    match image::guess_format(data) {
        Ok(ImageFormat::Jpeg) => Ok(Format::Jpeg),
        Ok(ImageFormat::Png) => Ok(Format::Png),
        Ok(ImageFormat::Gif) => Ok(Format::Gif),
        Ok(ImageFormat::WebP) => Ok(Format::Webp),
        _ => Err(Error::Unreadable),
    }
}

/// Reads a picture the right way up, unless it has more than `max` pixels.
pub(crate) fn read(data: &[u8], max: u64) -> Result<DynamicImage> {
    if format(data)? == Format::Jpeg {
        return read_jpeg(data, max, Orientation::NoTransforms);
    }
    let reader = ImageReader::new(Cursor::new(data)).with_guessed_format();
    let mut reader = reader.map_err(|_| Error::Unreadable)?;
    let mut limits = Limits::default();
    // A picture, and as much again to work on it.
    limits.max_alloc = Some(max * 4 * 2);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| Error::Unreadable)?;
    let (width, height) = decoder.dimensions();
    check(width, height, max)?;
    let turned = decoder.orientation().map_err(|_| Error::Unreadable)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| Error::Unreadable)?;
    image.apply_orientation(turned);
    Ok(image)
}

/// Its decoder is the only one with unsafe code, for speed. Asking for it directly allows
/// turning that code off. `turned` is how to turn it if it does not say.
pub(crate) fn read_jpeg(data: &[u8], max: u64, turned: Orientation) -> Result<DynamicImage> {
    let side = usize::from(u16::MAX);
    let options = DecoderOptions::default()
        .set_use_unsafe(false)
        .set_strict_mode(false)
        .set_max_width(side)
        .set_max_height(side)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().map_err(|_| Error::Unreadable)?;
    let (width, height) = decoder.dimensions().ok_or(Error::Unreadable)?;
    let length = |side: usize| u32::try_from(side).map_err(|_| Error::Unreadable);
    let (width, height) = (length(width)?, length(height)?);
    check(width, height, max)?;
    let turned = decoder
        .exif()
        .and_then(|exif| Orientation::from_exif_chunk(exif))
        .unwrap_or(turned);
    let pixels = decoder.decode().map_err(|_| Error::Unreadable)?;
    let image = RgbImage::from_raw(width, height, pixels).ok_or(Error::Unreadable)?;
    let mut image = DynamicImage::from(image);
    image.apply_orientation(turned);
    Ok(image)
}

pub(crate) fn check(width: u32, height: u32, max: u64) -> Result<()> {
    match u64::from(width) * u64::from(height) {
        0 => Err(Error::Unreadable),
        pixels if pixels > max => Err(Error::TooLarge),
        _ => Ok(()),
    }
}
