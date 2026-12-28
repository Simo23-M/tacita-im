//! Pictures in every other format, but only those that this device's owner chooses.
//!
//! What arrives is never read here: its formats are the few in `still.rs`. Whoever receives
//! one of these gets a JPEG, so their app does not need to know it.

use std::io::{Cursor, Read as _};

use flate2::read::GzDecoder;
use hayro_jpeg2000::integration::Jp2Decoder;
use heic::{DecoderConfig, ImageInfo, PixelLayout};
use image::codecs::tiff::TiffDecoder;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, Rgba32FImage};
use image_extras::dds::DdsDecoder;
use image_extras::icns::IcnsDecoder;
use image_extras::pcx::PCXDecoder;
use image_extras::sgi::SgiDecoder;
use image_extras::wbmp::WbmpDecoder;
use image_extras::xbm::XbmDecoder;
use image_extras::xpm::XpmDecoder;
use jxl_oxide::{AllocTracker, EnumColourEncoding, JxlImage, RenderingIntent};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::fontdb::Database;
use resvg::usvg::{FontdbResolver, ImageHrefResolver, Options, Resolvers, Tree};

use crate::still::{self, check};
use crate::{Error, MAX_OWN, PHOTO_SIDE, Result, colours, fit, psd, raw};

/// The number that HEIC and AVIF give to the colours of most phones.
const P3: u16 = 12;

/// How a compressed drawing begins.
const GZIP: &[u8] = &[0x1f, 0x8b];

/// A longer drawing is made to fill the memory.
const MAX_DRAWING: u64 = 64 << 20;

/// Reads a picture the right way up, in any format that this program knows.
pub(crate) fn read(data: &[u8]) -> Result<DynamicImage> {
    if still::format(data).is_ok() {
        return read_usual(data);
    }
    let cursor = Cursor::new(data);
    match kind(data).ok_or(Error::Unreadable)? {
        Kind::Known(ImageFormat::Tiff) => read_tiff(data),
        Kind::Known(format) => read_known(data, format),
        Kind::Raw => raw::preview(data).ok_or(Error::Unreadable),
        Kind::Heif => read_heif(data),
        Kind::Jp2 => decode(Jp2Decoder::new(cursor)),
        Kind::Jxl => read_jxl(data),
        Kind::Psd => psd::read(data),
        Kind::Svg => draw_svg(data),
        Kind::Icns => decode(IcnsDecoder::new(cursor)),
        Kind::Sgi => decode(SgiDecoder::new(cursor)),
        Kind::Xpm => decode(XpmDecoder::new(cursor)),
        Kind::Xbm => decode(XbmDecoder::new(cursor)),
        Kind::Pcx => decode(PCXDecoder::new(cursor)),
        Kind::Wbmp => decode(WbmpDecoder::new(cursor)),
    }
}

/// One of those that can arrive too.
fn read_usual(data: &[u8]) -> Result<DynamicImage> {
    let image = still::read(data, MAX_OWN)?;
    let reader = ImageReader::new(Cursor::new(data)).with_guessed_format();
    let decoder = reader.ok().and_then(|reader| reader.into_decoder().ok());
    let profile = decoder.and_then(|mut decoder| decoder.icc_profile().ok().flatten());
    Ok(with_profile(image, profile))
}

fn with_profile(image: DynamicImage, profile: Option<Vec<u8>>) -> DynamicImage {
    match profile {
        Some(profile) => colours::to_usual(image, &profile),
        None => image,
    }
}

enum Kind {
    Known(ImageFormat),
    /// What a camera has seen, and not a TIFF.
    Raw,
    /// Of phones: HEIC and AVIF.
    Heif,
    Jp2,
    Jxl,
    Psd,
    Svg,
    Icns,
    Sgi,
    Xpm,
    Xbm,
    Pcx,
    Wbmp,
}

/// From the first bytes. The names of files are often wrong.
fn kind(data: &[u8]) -> Option<Kind> {
    match image::guess_format(data) {
        Ok(ImageFormat::Avif) => return Some(Kind::Heif),
        Ok(format) => return Some(Kind::Known(format)),
        Err(_) => {}
    }
    let start = &data[..data.len().min(4096)];
    let has = |text: &[u8]| start.windows(text.len()).any(|part| part == text);
    Some(match start {
        [0xff, 0x0a, ..] | [0, 0, 0, 12, b'J', b'X', b'L', b' ', ..] => Kind::Jxl,
        [b'8', b'B', b'P', b'S', ..] => Kind::Psd,
        [b'i', b'c', b'n', b's', ..] => Kind::Icns,
        [0x01, 0xda, 0 | 1, 1 | 2, ..] => Kind::Sgi,
        // Without the box around it, and with it.
        [0xff, 0x4f, 0xff, 0x51, ..] | [0, 0, 0, 12, b'j', b'P', b' ', b' ', ..] => Kind::Jp2,
        _ if raw::is_raw(start) => Kind::Raw,
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Kind::Heif,
        _ if start.starts_with(GZIP) || has(b"<svg") => Kind::Svg,
        _ if has(b"/* XPM */") => Kind::Xpm,
        _ if has(b"#define") && has(b"_width") => Kind::Xbm,
        [0x0a, 0..=5, 0 | 1, 1 | 2 | 4 | 8, ..] => Kind::Pcx,
        // These say nothing about themselves, so they come last.
        _ if is_tga(start) => Kind::Known(ImageFormat::Tga),
        [0, 0, _, _, _, ..] => Kind::Wbmp,
        _ => return None,
    })
}

fn is_tga(start: &[u8]) -> bool {
    let Some(&[_, map, kind, .., bits, _]) = start.first_chunk::<18>() else {
        return false;
    };
    matches!((map, kind), (1, 1 | 9) | (0, 2 | 3 | 10 | 11))
        && matches!(bits, 8 | 15 | 16 | 24 | 32)
}

fn read_known(data: &[u8], format: ImageFormat) -> Result<DynamicImage> {
    let data = Cursor::new(data);
    match format {
        ImageFormat::Dds => decode(DdsDecoder::new(data)),
        ImageFormat::Tiff => decode(TiffDecoder::new(data)),
        _ => decode(ImageReader::with_format(data, format).into_decoder()),
    }
}

fn decode(decoder: image::ImageResult<impl ImageDecoder>) -> Result<DynamicImage> {
    let mut decoder = decoder.map_err(|_| Error::Unreadable)?;
    let (width, height) = decoder.dimensions();
    check(width, height, MAX_OWN)?;
    // The reader of TIFF does not find it any more once it has limits.
    let profile = decoder.icc_profile().ok().flatten();
    let mut limits = Limits::default();
    // Up to four numbers of four bytes for each pixel.
    limits.max_alloc = Some(MAX_OWN * 4 * 4);
    decoder.set_limits(limits).map_err(|_| Error::Unreadable)?;
    let turned = decoder.orientation().map_err(|_| Error::Unreadable)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| Error::Unreadable)?;
    image.apply_orientation(turned);
    let image = for_screens(image);
    Ok(with_profile(image, profile))
}

/// Pictures with a wide range, as HDR and EXR, count light. Screens want it as it is seen.
fn for_screens(image: DynamicImage) -> DynamicImage {
    if !matches!(
        image,
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_)
    ) {
        return image;
    }
    let mut image: Rgba32FImage = image.into_rgba32f();
    for pixel in image.pixels_mut() {
        let [red, green, blue, alpha] = pixel.0;
        let [red, green, blue] = [red, green, blue].map(|light| {
            let light = within(light);
            if light <= 0.003_130_8 {
                light * 12.92
            } else {
                1.055 * light.powf(1.0 / 2.4) - 0.055
            }
        });
        pixel.0 = [red, green, blue, within(alpha)];
    }
    DynamicImage::from(image).into_rgba8().into()
}

/// From 0 to 1. What is not a number becomes 0.
fn within(value: f32) -> f32 {
    if value > 0.0 { value.min(1.0) } else { 0.0 }
}

/// Most cameras write their own kind of TIFF, where the first picture can be tiny, or what
/// the sensor saw. The best is a JPEG hidden among the rest.
fn read_tiff(data: &[u8]) -> Result<DynamicImage> {
    let whole = || read_known(data, ImageFormat::Tiff);
    let Some(preview) = raw::preview(data) else {
        return whole();
    };
    let area = |(width, height): (u32, u32)| u64::from(width) * u64::from(height);
    let reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Tiff);
    match reader.into_dimensions() {
        Ok(size) if area(size) > area((preview.width(), preview.height())) => {
            whole().or(Ok(preview))
        }
        _ => Ok(preview),
    }
}

fn read_heif(data: &[u8]) -> Result<DynamicImage> {
    let mut limits = heic::Limits::default();
    limits.max_pixels = Some(MAX_OWN);
    limits.max_memory_bytes = Some(MAX_OWN * 4 * 4);
    let picture = DecoderConfig::new()
        .decode_request(data)
        .with_output_layout(PixelLayout::Rgba8)
        .with_limits(&limits)
        .decode()
        .map_err(|_| Error::Unreadable)?;
    // Already the right way up.
    let image = still::from_samples(picture.width, picture.height, 4, picture.data)?;
    let about = ImageInfo::from_bytes(data).map_err(|_| Error::Unreadable)?;
    Ok(match about.icc_profile {
        Some(profile) => colours::to_usual(image, &profile),
        None if about.color_primaries == P3 => colours::from_p3(image),
        None => image,
    })
}

fn read_jxl(data: &[u8]) -> Result<DynamicImage> {
    let limit = usize::try_from(MAX_OWN * 4 * 8).unwrap_or(usize::MAX);
    let mut image = JxlImage::builder()
        .alloc_tracker(AllocTracker::with_limit(limit))
        .read(data)
        .map_err(|_| Error::Unreadable)?;
    check(image.width(), image.height(), MAX_OWN)?;
    image.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    let picture = image.render_frame(0).map_err(|_| Error::Unreadable)?;
    // Already the right way up.
    let mut stream = picture.stream();
    let (width, height, channels) = (stream.width(), stream.height(), stream.channels());
    let mut samples = vec![0; width as usize * height as usize * channels as usize];
    stream.write_to_buffer::<u8>(&mut samples);
    still::from_samples(width, height, channels, samples)
}

fn fonts() -> Database {
    let mut fonts = Database::new();
    fonts.load_system_fonts();
    // The library does not know where Android keeps them.
    if cfg!(target_os = "android") {
        fonts.load_fonts_dir("/system/fonts");
        fonts.set_sans_serif_family("Roboto");
        fonts.set_serif_family("Noto Serif");
        fonts.set_monospace_family("Droid Sans Mono");
    }
    fonts
}

/// Draws as large as a photo, or smaller if there are few details to see.
fn draw_svg(data: &[u8]) -> Result<DynamicImage> {
    let mut text = Vec::new();
    let read = match data.starts_with(GZIP) {
        true => GzDecoder::new(data)
            .take(MAX_DRAWING + 1)
            .read_to_end(&mut text),
        false => data.take(MAX_DRAWING + 1).read_to_end(&mut text),
    };
    read.map_err(|_| Error::Unreadable)?;
    // What is inside must not be compressed again.
    if text.len() as u64 > MAX_DRAWING || text.starts_with(GZIP) {
        return Err(Error::TooLarge);
    }
    // Read only if there is something written.
    let fonts = FontdbResolver::new(fonts);
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            // It could take other files of this device with it.
            resolve_string: Box::new(|_, _, _| None),
            ..ImageHrefResolver::default()
        },
        font: &fonts,
    };
    let options = Options {
        font_family: "sans-serif".to_owned(),
        ..Options::default()
    };
    let tree = Tree::from_data(&text, &options, &resolvers).map_err(|_| Error::Unreadable)?;
    let size = tree.size().to_int_size();
    let longest = size.width().max(size.height()).max(1);
    // A small icon can be drawn at any size, and nobody wants to see its squares.
    let side = longest.clamp(PHOTO_SIDE / 2, PHOTO_SIDE);
    let scale = f64::from(side) / f64::from(longest);
    let scaled = |length: u32| (f64::from(length) * scale).round() as u32;
    let (width, height) = fit(
        scaled(size.width()).max(1),
        scaled(size.height()).max(1),
        side,
    );
    let mut pixels = Pixmap::new(width, height).ok_or(Error::TooLarge)?;
    let zoom = |new: u32, old: f32| new as f32 / old;
    let transform = Transform::from_scale(
        zoom(width, tree.size().width()),
        zoom(height, tree.size().height()),
    );
    resvg::render(&tree, transform, &mut pixels.as_mut());
    let straight = pixels.pixels().iter().flat_map(|pixel| {
        let pixel = pixel.demultiply();
        [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
    });
    still::from_samples(width, height, 4, straight.collect())
}
