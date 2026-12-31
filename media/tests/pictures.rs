//! What leaves, what arrives, and what is broken on purpose.

use std::io::Cursor;
use std::time::{Duration, Instant};

use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use tacita_media::{
    AVATAR_SIDE, Error, Format, Frames, MAX_AVATAR, MAX_PREVIEW, MAX_WALLPAPER, PHOTO_SIDE,
    PREVIEW_SIDE, Prepared, Size, WALLPAPER_SIDE, avatar, avatar_pixels, prepare_pixels, sticker,
    view, wallpaper, wallpaper_pixels,
};

const SECRET: &[u8] = b"45.4642N 9.1900E";

/// The left half is red, the right one blue.
fn halves(width: u32, height: u32) -> DynamicImage {
    let image = RgbImage::from_fn(width, height, |x, _| {
        Rgb(if x < width / 2 {
            [255, 0, 0]
        } else {
            [0, 0, 255]
        })
    });
    image.into()
}

fn write(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut data = Cursor::new(Vec::new());
    image.write_to(&mut data, format).unwrap();
    data.into_inner()
}

fn frames(data: &[u8], side: u32) -> tacita_media::Result<Frames> {
    Frames::new(data.into(), side)
}

fn hides_nothing(data: &[u8]) -> bool {
    !data.windows(SECRET.len()).any(|part| part == SECRET)
}

/// A JPEG that says where it was taken, and that it must be turned to the right.
fn with_exif(jpeg: &[u8]) -> Vec<u8> {
    let mut exif =
        b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
    exif.extend_from_slice(SECRET);
    let length = u16::try_from(exif.len() + 2).unwrap().to_be_bytes();
    [&jpeg[..2], &[0xff, 0xe1], &length, &exif, &jpeg[2..]].concat()
}

/// A GIF with a red, a green and a blue moment, and a comment.
fn moving_gif() -> Vec<u8> {
    let mut data = Vec::new();
    let colours = [255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0];
    let mut encoder = gif::Encoder::new(&mut data, 40, 20, &colours).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    let comment = gif::AnyExtension::from(gif::Extension::Comment);
    encoder.write_raw_extension(comment, &[SECRET]).unwrap();
    for colour in 0..3 {
        let frame = gif::Frame {
            width: 40,
            height: 20,
            delay: colour * 5,
            buffer: vec![colour as u8; 800].into(),
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    data
}

fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(body.len()).unwrap().to_le_bytes();
    let padding = vec![0; body.len() % 2];
    [&name[..], &length, body, &padding].concat()
}

/// The same in WebP, with metadata.
fn moving_webp() -> Vec<u8> {
    let mut chunks = chunk(
        b"VP8X",
        &[0x02 | 0x10 | 0x08 | 0x04, 0, 0, 0, 39, 0, 0, 19, 0, 0],
    );
    chunks.extend(chunk(b"ANIM", &[0; 6]));
    for colour in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] {
        let image = RgbaImage::from_pixel(40, 20, Rgba(colour));
        let still = write(&image.into(), ImageFormat::WebP);
        let header = [0, 0, 0, 0, 0, 0, 39, 0, 0, 19, 0, 0, 50, 0, 0, 0];
        chunks.extend(chunk(b"ANMF", &[&header, &still[12..]].concat()));
    }
    chunks.extend(chunk(b"EXIF", SECRET));
    chunks.extend(chunk(b"XMP ", &SECRET[1..]));
    let length = u32::try_from(chunks.len() + 4).unwrap().to_le_bytes();
    [b"RIFF", &length[..], b"WEBP", &chunks].concat()
}

fn prepare(data: &[u8]) -> Result<Prepared, Error> {
    tacita_media::prepare(data, Size::Usual)
}

fn check_moves(prepared: Prepared, format: Format) {
    assert!(prepared.animated && prepared.format == format);
    assert_eq!((prepared.width, prepared.height), (40, 20));
    assert!(hides_nothing(&prepared.data));
    let frames: Vec<_> = frames(&prepared.data, 20).unwrap().collect();
    let first = |index: usize| &frames[index].0.pixels[..4];
    assert_eq!(first(0), [255, 0, 0, 255]);
    assert_eq!(first(1), [0, 255, 0, 255]);
    assert_eq!(first(2), [0, 0, 255, 255]);
    assert_eq!(frames.len(), 3);
    assert_eq!((frames[0].0.width, frames[0].0.height), (20, 10));
}

#[test]
fn a_photo_is_turned_shrunk_and_cleaned() {
    let photo = with_exif(&write(&halves(3000, 1500), ImageFormat::Jpeg));
    assert!(!hides_nothing(&photo));
    let sent = prepare(&photo).unwrap();
    assert!(sent.format == Format::Jpeg && !sent.animated);
    assert_eq!((sent.width, sent.height), (PHOTO_SIDE / 2, PHOTO_SIDE));
    assert!(sent.reduced);
    assert!(hides_nothing(&sent.data));
    assert!(!sent.data.windows(4).any(|part| part == b"Exif"));

    // What was on the left is now above.
    let shown = view(&sent.data, 100).unwrap();
    assert_eq!((shown.width, shown.height), (50, 100));
    let top = &shown.pixels[..4];
    let bottom = &shown.pixels[shown.pixels.len() - 4..];
    assert!(top[0] > 240 && top[2] < 15, "{top:?}");
    assert!(bottom[0] < 15 && bottom[2] > 240, "{bottom:?}");

    let preview = view(&sent.preview, 1000).unwrap();
    assert_eq!(
        (preview.width, preview.height),
        (PREVIEW_SIDE / 2, PREVIEW_SIDE)
    );
    assert!(sent.preview.len() < MAX_PREVIEW);
}

/// Noise is what compresses the least.
fn noise(side: u32) -> Vec<u8> {
    let mut state = 1_u32;
    let noise = RgbImage::from_fn(side, side, |_, _| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [red, green, blue, _] = state.to_be_bytes();
        Rgb([red, green, blue])
    });
    write(&noise.into(), ImageFormat::Png)
}

#[test]
fn the_heaviest_preview_fits_in_a_message() {
    let sent = prepare(&noise(PREVIEW_SIDE)).unwrap();
    assert!((1..=MAX_PREVIEW).contains(&sent.preview.len()));
}

#[test]
fn the_picture_of_a_person_is_a_small_clean_square() {
    // Red, green and blue: only the middle remains.
    let wide = RgbImage::from_fn(1200, 400, |x, _| {
        let mut colour = [0; 3];
        colour[x as usize / 400] = 255;
        Rgb(colour)
    });
    let photo = with_exif(&write(&wide.into(), ImageFormat::Jpeg));
    let made = avatar(&photo).unwrap();
    assert_eq!((made.width, made.height), (AVATAR_SIDE, AVATAR_SIDE));
    assert!(hides_nothing(&made.data) && made.preview.is_empty());
    let shown = view(&made.data, AVATAR_SIDE).unwrap();
    for pixel in shown.pixels.chunks(4 * 100) {
        assert!(
            pixel[1] > 200 && pixel[0] < 50 && pixel[2] < 50,
            "{pixel:?}"
        );
    }
    let still = avatar(&moving_gif()).unwrap();
    assert_eq!((still.width, still.height, still.animated), (20, 20, false));
    assert_eq!(still.format, Format::Jpeg);
}

#[test]
fn the_heaviest_picture_of_a_person_fits_in_an_envelope() {
    let made = avatar(&noise(AVATAR_SIDE)).unwrap();
    assert!((1..=MAX_AVATAR).contains(&made.data.len()));
    let pixels = [0, 0, 0, 0].repeat(300 * 200);
    let made = avatar_pixels(300, 200, pixels).unwrap();
    assert_eq!((made.width, made.height), (200, 200));
}

#[test]
fn a_photo_behind_a_chat_is_clean_still_and_not_too_heavy() {
    let photo = with_exif(&write(&halves(3000, 1000), ImageFormat::Jpeg));
    let made = wallpaper(&photo).unwrap();
    // It also says that it must be turned.
    assert_eq!((made.width, made.height), (640, WALLPAPER_SIDE));
    assert!(hides_nothing(&made.data) && made.preview.is_empty());
    let still = wallpaper(&moving_gif()).unwrap();
    assert_eq!((still.format, still.animated), (Format::Jpeg, false));
    let heavy = wallpaper(&noise(WALLPAPER_SIDE)).unwrap();
    assert!((1..=MAX_WALLPAPER).contains(&heavy.data.len()));
    let pixels = [9, 9, 9, 255].repeat(30 * 20);
    let made = wallpaper_pixels(30, 20, pixels).unwrap();
    assert_eq!((made.width, made.height), (30, 20));
}

#[test]
fn a_small_photo_is_not_enlarged() {
    let sent = prepare(&write(&halves(30, 20), ImageFormat::Png)).unwrap();
    assert_eq!((sent.width, sent.height), (30, 20));
    assert!(!sent.reduced);
    let thin = prepare(&write(&halves(5000, 1), ImageFormat::Png)).unwrap();
    assert_eq!((thin.width, thin.height), (PHOTO_SIDE, 1));
}

#[test]
fn a_full_photo_keeps_its_pixels_and_nothing_else() {
    let photo = with_exif(&write(&halves(3000, 1500), ImageFormat::Jpeg));
    let sent = tacita_media::prepare(&photo, Size::Full).unwrap();
    assert_eq!((sent.width, sent.height), (1500, 3000));
    assert!(!sent.reduced && hides_nothing(&sent.data));
    assert!(sent.data.len() > prepare(&photo).unwrap().data.len());
}

/// Otherwise they could not open it.
#[test]
fn a_full_photo_is_not_larger_than_others_can_read() {
    for (width, height, expected) in [
        (4000, 4000, (4000, 4000)),
        (8000, 4000, (5656, 2828)),
        (70_000, 2, (65_535, 1)),
    ] {
        let pixels = vec![200; width as usize * height as usize * 4];
        let sent = prepare_pixels(width, height, pixels, Size::Full).unwrap();
        assert_eq!((sent.width, sent.height), expected);
        assert_eq!(sent.reduced, (width, height) != expected);
        assert!(view(&sent.data, 100).is_ok());
    }
}

#[test]
fn transparency_stays_in_stickers_and_is_white_in_photos() {
    let mut image = RgbaImage::from_pixel(1024, 512, Rgba([0, 0, 0, 0]));
    image.put_pixel(1023, 511, Rgba([0, 0, 0, 255]));
    let png = write(&image.into(), ImageFormat::Png);
    let sent = sticker(&png).unwrap();
    assert!(sent.format == Format::Webp && !sent.animated);
    assert_eq!((sent.width, sent.height), (512, 256));
    assert_eq!(view(&sent.data, 512).unwrap().pixels[..4], [0, 0, 0, 0]);
    let photo = prepare(&png).unwrap();
    assert_eq!(view(&photo.data, 512).unwrap().pixels[..4], [255; 4]);

    // Flutter wants the colours multiplied by alpha.
    let half = RgbaImage::from_pixel(8, 8, Rgba([200, 100, 0, 128]));
    let shown = view(&write(&half.into(), ImageFormat::Png), 8).unwrap();
    assert_eq!(shown.pixels[..4], [100, 50, 0, 128]);
}

#[test]
fn what_moves_keeps_moving_without_what_is_hidden() {
    for data in [moving_gif(), moving_webp()] {
        assert!(!hides_nothing(&data));
        let format = match data.starts_with(b"GIF") {
            true => Format::Gif,
            false => Format::Webp,
        };
        check_moves(prepare(&data).unwrap(), format);
        check_moves(sticker(&data).unwrap(), format);
        assert_eq!(view(&data, 40).unwrap().pixels[..4], [255, 0, 0, 255]);
    }
    let frames = frames(&moving_gif(), 40).unwrap();
    let times: Vec<_> = frames.map(|(_, lasts)| lasts.as_millis()).collect();
    assert_eq!(times, [100, 50, 100]);
}

#[test]
fn lines_out_of_order_are_put_back() {
    let mut data = Vec::new();
    let colours: Vec<u8> = (0..8).flat_map(|line| [line * 30; 3]).collect();
    let mut encoder = gif::Encoder::new(&mut data, 8, 8, &colours).unwrap();
    let order = [0, 4, 2, 6, 1, 3, 5, 7];
    for _ in 0..2 {
        let frame = gif::Frame {
            width: 8,
            height: 8,
            interlaced: true,
            buffer: order.iter().flat_map(|&line| [line; 8]).collect(),
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    for data in [&prepare(&data).unwrap().data, &data] {
        let shown = view(data, 8).unwrap().pixels;
        let lines: Vec<_> = shown.chunks(32).map(|line| line[0] / 30).collect();
        assert_eq!(lines, [0, 1, 2, 3, 4, 5, 6, 7]);
    }
}

#[test]
fn what_does_not_move_becomes_a_photo() {
    for format in [ImageFormat::Gif, ImageFormat::WebP] {
        let sent = prepare(&write(&halves(30, 20), format)).unwrap();
        assert!(sent.format == Format::Jpeg && !sent.animated);
    }
    let still = write(&halves(30, 20), ImageFormat::WebP);
    assert_eq!(frames(&still, 9).err(), Some(Error::Unreadable));
    let jpeg = write(&halves(30, 20), ImageFormat::Jpeg);
    assert_eq!(frames(&jpeg, 9).err(), Some(Error::Unreadable));
}

#[test]
fn photos_in_black_and_white_are_photos_too() {
    let grey = DynamicImage::from(image::GrayImage::from_pixel(8, 8, image::Luma([90])));
    let shown = view(&write(&grey, ImageFormat::Jpeg), 8).unwrap();
    assert_eq!(shown.pixels[..4], [90, 90, 90, 255]);
}

#[test]
fn pixels_read_by_the_system_are_enough() {
    let pixels = halves(30, 20).into_rgba8().into_raw();
    let sent = prepare_pixels(30, 20, pixels.clone(), Size::Usual).unwrap();
    assert_eq!((sent.width, sent.height), (30, 20));
    let error = prepare_pixels(30, 21, pixels, Size::Usual).err();
    assert_eq!(error, Some(Error::Unreadable));
}

#[test]
fn small_files_that_become_enormous_are_refused() {
    // 5000 x 5000 pixels of the same colour take little space.
    let large = write(&DynamicImage::new_luma8(5000, 5000), ImageFormat::Png);
    assert_eq!(view(&large, 100).err(), Some(Error::TooLarge));
    let mut gif = moving_gif();
    gif[6..10].copy_from_slice(&[0xff; 4]);
    let started = Instant::now();
    assert!(frames(&gif, 100).is_err());
    assert!(view(&gif, 100).is_err() && prepare(&gif).is_err());
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn broken_files_never_panic() {
    let small = halves(24, 16);
    let mut files = vec![moving_gif(), moving_webp(), Vec::new(), b"hello".to_vec()];
    for format in [
        ImageFormat::Jpeg,
        ImageFormat::Png,
        ImageFormat::Gif,
        ImageFormat::WebP,
    ] {
        files.push(write(&small, format));
    }
    files.push(with_exif(&write(&small, ImageFormat::Jpeg)));
    let read = |data: &[u8]| {
        let _ = (prepare(data), sticker(data), view(data, 50));
        if let Ok(frames) = frames(data, 50) {
            frames.take(10).for_each(drop);
        }
    };
    let started = Instant::now();
    for file in &files {
        for length in (0..file.len()).step_by(1 + file.len() / 100) {
            read(&file[..length]);
        }
        for at in 0..file.len().min(400) {
            for value in [0, 0x7f, 0xff] {
                let mut bad = file.clone();
                bad[at] = value;
                read(&bad);
            }
        }
    }
    assert!(started.elapsed() < Duration::from_secs(60));
}
