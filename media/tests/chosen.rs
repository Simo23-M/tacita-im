//! Pictures in formats that only this device's owner can choose.

use std::io::{Cursor, Write as _};
use std::time::{Duration, Instant};

use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::tiff::TiffEncoder;
use image::{
    AnimationDecoder as _, DynamicImage, ImageEncoder as _, ImageFormat, Rgb, Rgb32FImage, RgbImage,
};
use tacita_media::{Error, Format, Prepared, Size, sticker, sticker_pixels, view};

fn prepare(data: &[u8]) -> Result<Prepared, Error> {
    tacita_media::prepare(data, Size::Usual)
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WIDE: [u8; 3] = [215, 93, 31];

/// The left half is red, the right one blue.
fn halves(width: u32, height: u32) -> DynamicImage {
    RgbImage::from_fn(width, height, |x, _| {
        Rgb(if x < width / 2 { RED } else { BLUE })
    })
    .into()
}

fn write(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut data = Cursor::new(Vec::new());
    image.write_to(&mut data, format).unwrap();
    data.into_inner()
}

/// Each is the same picture, written by another program.
const SAMPLES: [(&str, &[u8]); 13] = [
    ("avif", include_bytes!("samples/halves.avif")),
    ("dds", include_bytes!("samples/halves.dds")),
    ("heic", include_bytes!("samples/halves.heic")),
    ("heic, turned", include_bytes!("samples/turned.heic")),
    ("icns", include_bytes!("samples/halves.icns")),
    ("jp2", include_bytes!("samples/halves.jp2")),
    ("jxl", include_bytes!("samples/halves.jxl")),
    ("pcx", include_bytes!("samples/halves.pcx")),
    ("psd", include_bytes!("samples/halves.psd")),
    ("sgi", include_bytes!("samples/halves.sgi")),
    ("wbmp", include_bytes!("samples/halves.wbmp")),
    ("xbm", include_bytes!("samples/halves.xbm")),
    ("xpm", include_bytes!("samples/halves.xpm")),
];

const SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='48' height='32'>
    <rect width='24' height='32' fill='red'/><rect x='24' width='24' height='32' fill='blue'/>
    </svg>";

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut writer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    writer.write_all(data).unwrap();
    writer.finish().unwrap()
}

/// In every format, with its name.
fn all() -> Vec<(String, Vec<u8>)> {
    let samples = SAMPLES.map(|(name, data)| (name.to_owned(), data.to_vec()));
    let written = [
        ImageFormat::Bmp,
        ImageFormat::Farbfeld,
        ImageFormat::Hdr,
        ImageFormat::Ico,
        ImageFormat::OpenExr,
        ImageFormat::Pnm,
        ImageFormat::Qoi,
        ImageFormat::Tga,
        ImageFormat::Tiff,
    ]
    .map(|format| {
        let image = match format {
            ImageFormat::Farbfeld => halves(48, 32).into_rgba16().into(),
            ImageFormat::Ico => halves(48, 32).into_rgba8().into(),
            ImageFormat::Hdr | ImageFormat::OpenExr => halves(48, 32).into_rgb32f().into(),
            _ => halves(48, 32),
        };
        (format!("{format:?}"), write(&image, format))
    });
    let drawings = [
        ("svg".to_owned(), SVG.into()),
        ("svgz".to_owned(), gzip(SVG.as_bytes())),
    ];
    samples.into_iter().chain(written).chain(drawings).collect()
}

/// The colours in the middle of the two halves.
fn colours(data: &[u8]) -> [[u8; 3]; 2] {
    let shown = view(data, 400).unwrap();
    let at = |x: u32| {
        let at = (shown.height / 2 * shown.width + x) as usize * 4;
        [0, 1, 2].map(|part| shown.pixels[at + part])
    };
    [at(shown.width / 4), at(shown.width * 3 / 4)]
}

fn close(one: [u8; 3], other: [u8; 3]) -> bool {
    one.iter()
        .zip(other)
        .all(|(one, other)| one.abs_diff(other) < 8)
}

#[test]
fn every_format_becomes_the_same_photo() {
    for (name, data) in all() {
        let sent = prepare(&data).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert!(sent.format == Format::Jpeg && !sent.animated, "{name}");
        match name.as_str() {
            "icns" => assert_eq!((sent.width, sent.height), (32, 32)),
            // They have no size of their own.
            "svg" | "svgz" => assert_eq!((sent.width, sent.height), (1024, 683)),
            _ => assert_eq!((sent.width, sent.height), (48, 32), "{name}"),
        }
        let [left, right] = colours(&sent.data);
        let (red, blue) = match name.as_str() {
            // These have only black and white.
            "wbmp" | "xbm" => ([255; 3], [0; 3]),
            _ => (RED, BLUE),
        };
        assert!(
            close(left, red) && close(right, blue),
            "{name}: {left:?} {right:?}"
        );
        assert_eq!(sticker(&data).unwrap().format, Format::Webp, "{name}");
    }
}

#[test]
fn what_arrives_is_only_in_the_few_formats_of_before() {
    for (name, data) in all() {
        assert_eq!(view(&data, 400).err(), Some(Error::Unreadable), "{name}");
    }
}

#[test]
fn broken_files_never_panic() {
    let photoshop = [(1, 1, 8), (2, 1, 8), (3, 4, 16), (4, 4, 8)];
    let photoshop = photoshop.map(|(mode, channels, bits)| {
        let planes = vec![9; 48 * 32 * channels as usize * bits as usize / 8];
        (
            format!("psd {mode}"),
            psd(1, mode, bits, (48, 32), -1, &planes),
        )
    });
    let cameras = [("raw".to_owned(), camera(b"IIU\0", 6))];
    for (name, data) in all().into_iter().chain(photoshop).chain(cameras) {
        let step = data.len() / 60 + 1;
        for end in (0..data.len()).step_by(step) {
            let _ = prepare(&data[..end]);
            let mut wrong = data.clone();
            for value in [0, 0x7f, 0xff] {
                wrong[end] = value;
                let _ = prepare(&wrong);
            }
        }
        assert!(prepare(&data[..8.min(data.len())]).is_err(), "{name}");
    }
    assert!(prepare(b"").is_err());
}

#[test]
fn what_is_too_large_is_refused_before_it_fills_the_memory() {
    let mut bmp = write(&halves(48, 32), ImageFormat::Bmp);
    bmp[18..26].copy_from_slice(&[0, 0xff, 0, 0, 0, 0xff, 0, 0]);
    assert_eq!(prepare(&bmp).err(), Some(Error::TooLarge));
    let photoshop = psd(1, 3, 8, (65_000, 65_000), 0, &[]);
    assert_eq!(prepare(&photoshop).err(), Some(Error::TooLarge));
    // Little on disk, and a lot once it is open.
    let bomb = gzip(&vec![b' '; (64 << 20) + 1]);
    assert_eq!(prepare(&bomb).err(), Some(Error::TooLarge));
    assert_eq!(
        prepare(&gzip(&gzip(SVG.as_bytes()))).err(),
        Some(Error::TooLarge)
    );
}

#[test]
fn what_only_looks_like_many_pictures_takes_little_time() {
    let start = Instant::now();
    let mut data = b"FUJIFILMCCD-RAW".to_vec();
    data.extend([0xff, 0xd8, 0xff].repeat(200_000));
    assert_eq!(prepare(&data).err(), Some(Error::Unreadable));
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_drawing_takes_no_other_file_with_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("secret.png");
    std::fs::write(&path, write(&halves(48, 32), ImageFormat::Png)).unwrap();
    let path = path.to_str().unwrap();
    for link in [path.to_owned(), format!("file://{path}")] {
        let svg = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='48' height='32'>
            <image width='48' height='32' href='{link}'/></svg>"
        );
        let [left, right] = colours(&prepare(svg.as_bytes()).unwrap().data);
        assert_eq!([left, right], [[255; 3]; 2]);
    }
}

#[test]
fn half_transparent_colours_of_a_drawing_stay_the_same() {
    let svg = SVG.replace("fill='red'", "fill='red' fill-opacity='0.5'");
    let sent = sticker(svg.as_bytes()).unwrap();
    let shown = view(&sent.data, 512).unwrap();
    // Drawn half as bright, as screens want what is half transparent.
    assert!(close([0, 1, 2].map(|part| shown.pixels[part]), [128, 0, 0]));
    assert!(shown.pixels[3].abs_diff(128) < 2);
}

#[test]
fn a_wide_drawing_is_as_long_as_a_photo() {
    let svg = SVG.replace("width='48' height='32'>", "width='9000' height='3000'>");
    let sent = prepare(svg.as_bytes()).unwrap();
    assert_eq!((sent.width, sent.height), (2048, 683));
}

#[test]
fn light_becomes_what_is_seen() {
    let half = Rgb32FImage::from_pixel(8, 8, Rgb([0.5, 7.0, f32::NAN]));
    let sent = prepare(&write(&half.into(), ImageFormat::OpenExr)).unwrap();
    let [seen, _] = colours(&sent.data);
    assert!(close(seen, [188, 255, 0]), "{seen:?}");
}

#[test]
fn dark_light_is_not_lost() {
    // Below a certain point the curve is a line.
    let dark = Rgb32FImage::from_pixel(8, 8, Rgb([0.002, 0.0, 0.0]));
    let sent = sticker(&write(&dark.into(), ImageFormat::OpenExr)).unwrap();
    assert_eq!(colours(&sent.data)[0], [7, 0, 0]);
}

/// 200, 100, 50 on the scale of the screens of phones, called P3.
fn wide(write: impl FnOnce(&mut Vec<u8>, Vec<u8>, &RgbImage)) -> Vec<u8> {
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let mut data = Vec::new();
    let image = RgbImage::from_pixel(16, 16, Rgb([200, 100, 50]));
    write(&mut data, profile, &image);
    data
}

#[test]
fn colours_of_better_screens_become_the_usual_ones() {
    let png = wide(|data, profile, image| {
        let mut encoder = PngEncoder::new(data);
        encoder.set_icc_profile(profile).unwrap();
        image.write_with_encoder(encoder).unwrap();
    });
    let jpeg = wide(|data, profile, image| {
        let mut encoder = JpegEncoder::new_with_quality(data, 100);
        encoder.set_icc_profile(profile).unwrap();
        image.write_with_encoder(encoder).unwrap();
    });
    let tiff = wide(|data, profile, image| {
        let mut encoder = TiffEncoder::new(Cursor::new(data));
        encoder.set_icc_profile(profile).unwrap();
        image.write_with_encoder(encoder).unwrap();
    });
    let samples: [(&str, &[u8]); 6] = [
        ("png", &png),
        ("jpeg", &jpeg),
        ("tiff", &tiff),
        ("jxl", include_bytes!("samples/wide.jxl")),
        // The first names the colours, and the second has a profile.
        ("heic", include_bytes!("samples/wide.heic")),
        ("avif", include_bytes!("samples/wide.avif")),
    ];
    for (name, data) in samples {
        let [seen, _] = colours(&sticker(data).unwrap().data);
        assert!(close(seen, WIDE), "{name}: {seen:?}");
    }
}

#[test]
fn a_wrong_profile_changes_nothing() {
    let png = |image: DynamicImage, profile: &[u8]| {
        let mut data = Vec::new();
        let mut encoder = PngEncoder::new(&mut data);
        encoder.set_icc_profile(profile.to_vec()).unwrap();
        image.write_with_encoder(encoder).unwrap();
        colours(&sticker(&data).unwrap().data)
    };
    assert_eq!(png(halves(48, 32), b"nothing"), [RED, BLUE]);
    // This one is for pictures with colours.
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let grey = halves(48, 32).into_luma8().into();
    let [left, right] = png(grey, &profile);
    assert!(left == [left[0]; 3] && right == [right[0]; 3]);
}

/// A TIFF without compression, that says how to turn it.
fn tiff(image: &RgbImage, turned: u32) -> Vec<u8> {
    let (width, height) = image.dimensions();
    let mut data = b"II*\0\x08\0\0\0".to_vec();
    let fields = [
        (0x100, width),
        (0x101, height),
        (0x102, 8),
        (0x103, 1),
        (0x106, 2),
        // The pixels begin after ten fields.
        (0x111, 8 + 2 + 10 * 12 + 4),
        (0x112, turned),
        (0x115, 3),
        (0x116, height),
        (0x117, width * height * 3),
    ];
    data.extend((fields.len() as u16).to_le_bytes());
    for (tag, value) in fields {
        data.extend(u16::to_le_bytes(tag));
        data.extend([4, 0, 1, 0, 0, 0]);
        data.extend(value.to_le_bytes());
    }
    data.extend([0; 4]);
    data.extend(image.as_raw());
    data
}

#[test]
fn a_scan_is_turned_too() {
    let image = halves(48, 32).into_rgb8();
    let sent = prepare(&tiff(&image, 1)).unwrap();
    assert_eq!((sent.width, sent.height), (48, 32));
    let sent = prepare(&tiff(&image, 6)).unwrap();
    assert_eq!((sent.width, sent.height), (32, 48));
}

/// A file of Photoshop that is not compressed. `layers` below zero says that the channel
/// after the colours is what can be seen through.
fn psd(
    version: u16,
    mode: u16,
    bits: u16,
    size: (u32, u32),
    layers: i16,
    planes: &[u8],
) -> Vec<u8> {
    let bytes = size.0 as usize * size.1 as usize * usize::from(bits / 8);
    let mut data = b"8BPS".to_vec();
    data.extend(version.to_be_bytes());
    data.extend([0; 6]);
    let channels = if planes.is_empty() {
        4
    } else {
        planes.len() / bytes
    };
    data.extend((channels as u16).to_be_bytes());
    data.extend(size.1.to_be_bytes());
    data.extend(size.0.to_be_bytes());
    data.extend(bits.to_be_bytes());
    data.extend(mode.to_be_bytes());
    // Colour 7 is red and 9 is blue.
    let mut palette = [0; 768];
    palette[7] = 255;
    palette[512 + 9] = 255;
    let palette = if mode == 2 { &palette[..] } else { &[] };
    data.extend((palette.len() as u32).to_be_bytes());
    data.extend(palette);
    data.extend([0, 0, 0, 2, 5, 5]);
    // The layers, and the number of those that follow.
    let mut inside = match version {
        1 => vec![0, 0, 0, 2],
        _ => vec![0, 0, 0, 0, 0, 0, 0, 2],
    };
    inside.extend(layers.to_be_bytes());
    match version {
        1 => data.extend((inside.len() as u32).to_be_bytes()),
        _ => data.extend((inside.len() as u64).to_be_bytes()),
    }
    data.extend(inside);
    data.extend([0, 0]);
    data.extend(planes);
    data
}

#[test]
fn photoshop_has_many_ways_to_write_a_colour() {
    // One value for each half, in every channel.
    let write = |version, mode, bits: u16, layers, channels: &[[u8; 2]]| {
        let wide = usize::from(bits / 8);
        let mut planes = Vec::new();
        for [left, right] in channels {
            for _ in 0..4 {
                for value in [left, left, right, right] {
                    // The second byte is only for the finest shades.
                    planes.extend([*value, 77].iter().take(wide));
                }
            }
        }
        let data = psd(version, mode, bits, (4, 4), layers, &planes);
        colours(&sticker(&data).unwrap().data)
    };
    let rgb = [[255, 0], [0, 0], [0, 255]];
    assert_eq!(write(1, 3, 8, 0, &rgb), [RED, BLUE]);
    assert_eq!(write(1, 3, 16, 0, &rgb), [RED, BLUE]);
    assert_eq!(write(2, 3, 8, 0, &rgb), [RED, BLUE]);
    assert_eq!(write(1, 1, 8, 0, &[[30, 200]]), [[30; 3], [200; 3]]);
    assert_eq!(write(1, 2, 8, 0, &[[7, 9]]), [RED, BLUE]);
    // Ink: all of it is black, and none is white.
    let ink = [[255, 255], [0, 255], [0, 255], [255, 0]];
    assert_eq!(write(1, 4, 8, 0, &ink), [RED, [0; 3]]);

    // A fourth channel is transparency only if the file says so.
    let clear = [rgb[0], rgb[1], rgb[2], [255, 0]];
    let alpha = |layers| {
        let planes: Vec<u8> = clear
            .iter()
            .flat_map(|[left, right]| [*left, *left, *right, *right].repeat(4))
            .collect();
        let sent = sticker(&psd(1, 3, 8, (4, 4), layers, &planes)).unwrap();
        let shown = view(&sent.data, 4).unwrap().pixels;
        [shown[3], shown[15]]
    };
    assert_eq!(alpha(-1), [255, 0]);
    assert_eq!(alpha(1), [255, 255]);
}

#[test]
fn photoshop_files_without_their_palette_are_refused() {
    let mut data = psd(1, 1, 8, (4, 4), 0, &[7; 16]);
    assert!(prepare(&data).is_ok());
    // Now each number should be a place in a palette that is not there.
    data[25] = 2;
    assert_eq!(prepare(&data).err(), Some(Error::Unreadable));
}

#[test]
fn compressed_photoshop_files_can_have_more_channels_than_colours() {
    for version in [1, 2] {
        // Red, green, blue, and a selection that someone has saved.
        let planes = [[255, 255, 0, 0], [0; 4], [0, 0, 255, 255], [9; 4]];
        let planes: Vec<u8> = planes.iter().flat_map(|row| row.repeat(4)).collect();
        let mut data = psd(version, 3, 8, (4, 4), 0, &planes);
        data.truncate(data.len() - planes.len() - 1);
        data.push(1);
        // How long each row is, and then the rows: here each is only copied.
        for _ in 0..16 {
            let length = 5_u32.to_be_bytes();
            data.extend(if version == 1 { &length[2..] } else { &length });
        }
        for row in planes.chunks(4) {
            data.push(3);
            data.extend(row);
        }
        assert_eq!(colours(&sticker(&data).unwrap().data), [RED, BLUE]);
    }
}

/// The file of a camera held as `turned` says, with a small picture, the finished one, and
/// what the sensor saw, that begins as a JPEG but is not one.
fn camera(start: &[u8], turned: u8) -> Vec<u8> {
    let mut data = start.to_vec();
    // A directory with only how it was held.
    data.extend([8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, turned, 0, 0, 0]);
    data.extend([0; 4]);
    data.extend([9; 300]);
    data.extend(write(&halves(12, 8), ImageFormat::Jpeg));
    data.extend([0xff, 0xd8, 0xff, 0xc3, 0, 9, 9, 9]);
    data.extend(write(&halves(480, 320), ImageFormat::Jpeg));
    data.extend([9; 3000]);
    data
}

#[test]
fn cameras_hide_a_finished_picture_in_what_they_saw() {
    // TIFF, Panasonic and Olympus.
    for start in [b"II*\0", b"IIU\0", b"IIRO", b"IIRS"] {
        let sent = prepare(&camera(start, 1)).unwrap();
        assert_eq!((sent.width, sent.height), (480, 320));
        let [left, right] = colours(&sent.data);
        assert!(close(left, RED) && close(right, BLUE));
        // Held on its side.
        let sent = prepare(&camera(start, 6)).unwrap();
        assert_eq!((sent.width, sent.height), (320, 480));
    }
    let others: [&[u8]; 5] = [
        b"FUJIFILMCCD-RAW 0201",
        b"\0MRM",
        b"FOVb",
        b"II\x1a\0\0\0HEAPCCDR",
        b"\0\0\0\x18ftypcrx \0\0\0\x01",
    ];
    for start in others {
        let sent = prepare(&camera(start, 6)).unwrap();
        assert_eq!((sent.width, sent.height), (480, 320), "{start:?}");
    }
    // Some of Olympus write their numbers the other way round.
    let mut olympus = b"MMOR\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
    olympus.extend(write(&halves(480, 320), ImageFormat::Jpeg));
    let sent = prepare(&olympus).unwrap();
    assert_eq!((sent.width, sent.height), (320, 480));
    // The latest of Canon write how they were held in a box.
    let canon = [
        b"\0\0\0\x18ftypcrx \0\0\0\x01CMT1",
        &camera(b"II*\0", 6)[..],
    ]
    .concat();
    let sent = prepare(&canon).unwrap();
    assert_eq!((sent.width, sent.height), (320, 480));
}

#[test]
fn a_scan_is_not_replaced_by_its_small_copy() {
    let mut scan = write(&halves(48, 32), ImageFormat::Tiff);
    scan.extend(write(&halves(12, 8), ImageFormat::Jpeg));
    let sent = prepare(&scan).unwrap();
    assert_eq!((sent.width, sent.height), (48, 32));
}

#[test]
fn a_png_that_moves_becomes_a_gif() {
    let moving = |moments: u32, width: u32, height: u32| {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_animated(moments, 0).unwrap();
        encoder.set_frame_delay(1, 5).unwrap();
        let mut writer = encoder.write_header().unwrap();
        for moment in 0..moments {
            let colour = if moment == 0 { RED } else { BLUE };
            writer
                .write_image_data(&colour.repeat((width * height) as usize))
                .unwrap();
        }
        writer.finish().unwrap();
        data
    };
    for sent in [
        prepare(&moving(3, 40, 20)).unwrap(),
        sticker(&moving(3, 40, 20)).unwrap(),
    ] {
        assert!(sent.format == Format::Gif && sent.animated);
        assert_eq!((sent.width, sent.height), (40, 20));
        // It goes on without end.
        assert!(sent.data.windows(11).any(|part| part == b"NETSCAPE2.0"));
        let frames = GifDecoder::new(Cursor::new(&sent.data))
            .unwrap()
            .into_frames();
        let frames = frames.collect_frames().unwrap();
        let seen = frames.iter().map(|frame| {
            assert_eq!(Duration::from(frame.delay()).as_millis(), 200);
            let [red, green, blue, _] = frame.buffer().get_pixel(20, 10).0;
            [red, green, blue]
        });
        assert_eq!(seen.collect::<Vec<_>>(), [RED, BLUE, BLUE]);
    }
    let still = prepare(&moving(1, 40, 20)).unwrap();
    assert!(still.format == Format::Jpeg && !still.animated);
    // As with every other that moves.
    let large = moving(2, 2_001, 2_000);
    assert_eq!(prepare(&large).err(), Some(Error::TooLarge));
}

#[test]
fn stickers_can_come_from_the_system_too() {
    let pixels = halves(600, 300).into_rgba8().into_raw();
    let sent = sticker_pixels(600, 300, pixels.clone()).unwrap();
    assert_eq!(
        (sent.format, sent.width, sent.height),
        (Format::Webp, 512, 256)
    );
    assert_eq!(
        sticker_pixels(600, 301, pixels).err(),
        Some(Error::Unreadable)
    );
}
