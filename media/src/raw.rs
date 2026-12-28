//! What cameras write when they are asked for everything that the sensor saw. Each maker
//! has a format, but all put a finished JPEG inside, for whoever cannot wait: looking for
//! it is enough to read all of them.

use std::cmp::Reverse;
use std::io::Cursor;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader};

use crate::{MAX_OWN, still};

/// More than any camera writes. What is not a picture may look like one.
const MOST: usize = 256;

/// How a JPEG begins.
const START: &[u8] = &[0xff, 0xd8, 0xff];

/// Whether a file that is not a TIFF comes from a camera.
pub(crate) fn is_raw(data: &[u8]) -> bool {
    const STARTS: [&[u8]; 9] = [
        b"FUJIFILMCCD-RAW",
        // Panasonic, then Olympus.
        b"IIU\0",
        b"IIRO",
        b"IIRS",
        b"MMOR",
        // Minolta and Sigma.
        b"\0MRM",
        b"FOVb",
        // Canon, before and after it used TIFF.
        b"II\x1a\0\0\0HEAPCCDR",
        b"\0\0\0\x18ftypcrx ",
    ];
    STARTS.iter().any(|start| data.starts_with(start))
}

/// The largest finished picture in the file of a camera, the right way up.
pub(crate) fn preview(data: &[u8]) -> Option<DynamicImage> {
    let starts = data.windows(START.len()).enumerate();
    let starts = starts.filter(|(_, bytes)| *bytes == START);
    // Each goes on until its end, wherever it is.
    let mut jpegs: Vec<_> = starts
        .take(MOST)
        .filter_map(|(at, _)| Some((area(&data[at..])?, &data[at..])))
        .collect();
    jpegs.sort_by_key(|(area, _)| Reverse(*area));
    let turned = orientation(data).unwrap_or(Orientation::NoTransforms);
    // What the sensor saw can be a JPEG too, of a kind that is not for looking at.
    let read = |(_, jpeg)| still::read_jpeg(jpeg, MAX_OWN, turned).ok();
    jpegs.into_iter().find_map(read)
}

fn area(jpeg: &[u8]) -> Option<u64> {
    let reader = ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg);
    let (width, height) = reader.into_decoder().ok()?.dimensions();
    Some(u64::from(width) * u64::from(height))
}

/// How the camera was held. It is written as in Exif, at the beginning or, by the latest
/// ones of Canon, in a box.
fn orientation(data: &[u8]) -> Option<Orientation> {
    const BOX: &[u8] = b"CMT1";
    let start = &data[..data.len().min(4096)];
    let inside = start.windows(BOX.len()).position(|name| name == BOX);
    let data = &data[inside.map_or(0, |at| at + BOX.len())..];
    // Some change the number that comes after the order of the bytes.
    let mut exif = data[..data.len().min(64 << 10)].to_vec();
    match exif.first_chunk::<4>()? {
        b"IIU\0" | b"IIRO" | b"IIRS" => exif[..4].copy_from_slice(b"II*\0"),
        b"MMOR" => exif[..4].copy_from_slice(b"MM\0*"),
        _ => {}
    }
    Orientation::from_exif_chunk(&exif)
}
