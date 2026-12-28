//! Files of Photoshop. They end with the picture as it looks, for whoever does not know how
//! to put the layers together.

use image::DynamicImage;

use crate::still::{self, check};
use crate::{Error, MAX_OWN, Result};

const GREY: u16 = 1;
const INDEXED: u16 = 2;
const RGB: u16 = 3;
const CMYK: u16 = 4;

/// Reads the numbers of a file one after the other.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length).ok_or(Error::Unreadable)?;
        self.0 = rest;
        Ok(taken)
    }

    fn number(&mut self, bytes: usize) -> Result<usize> {
        let bytes = self.take(bytes)?;
        let number = bytes
            .iter()
            .fold(0_u64, |all, &byte| all << 8 | u64::from(byte));
        usize::try_from(number).map_err(|_| Error::Unreadable)
    }
}

pub(crate) fn read(data: &[u8]) -> Result<DynamicImage> {
    let mut file = Reader(data.get(4..).ok_or(Error::Unreadable)?);
    // The second is for very large ones, whose lengths take twice the space.
    let large = match file.number(2)? {
        1 => false,
        2 => true,
        _ => return Err(Error::Unreadable),
    };
    file.take(6)?;
    let channels = file.number(2)?;
    let side = |file: &mut Reader| u32::try_from(file.number(4)?).map_err(|_| Error::Unreadable);
    let (height, width) = (side(&mut file)?, side(&mut file)?);
    let bytes = match file.number(2)? {
        8 => 1,
        16 => 2,
        _ => return Err(Error::Unreadable),
    };
    let mode = file.number(2)? as u16;
    check(width, height, MAX_OWN)?;

    let length = file.number(4)?;
    let palette = file.take(length)?;
    let length = file.number(4)?;
    file.take(length)?;
    let length = file.number(if large { 8 } else { 4 })?;
    let mut layers = Reader(file.take(length)?);
    // The number of layers is below zero if the first channel after the colours is what
    // can be seen through. Otherwise it is only a selection that someone has saved.
    let _ = layers.number(if large { 8 } else { 4 });
    let see_through = layers.number(2).is_ok_and(|count| count & 0x8000 != 0);

    let colours = match mode {
        GREY | INDEXED => 1,
        RGB => 3,
        CMYK => 4,
        _ => return Err(Error::Unreadable),
    };
    if channels < colours || mode == INDEXED && palette.len() < 768 {
        return Err(Error::Unreadable);
    }
    let used = colours + usize::from(see_through && channels > colours);

    // One channel after the other, and only the highest byte of each number.
    let row = width as usize * bytes;
    let area = width as usize * height as usize;
    let mut planes = Vec::with_capacity(area * used);
    match file.number(2)? {
        0 => {
            let all = file.take(row * height as usize * used)?;
            planes.extend(all.iter().step_by(bytes));
        }
        1 => {
            let rows = height as usize * channels;
            let size = if large { 4 } else { 2 };
            let mut lengths = Reader(file.take(rows * size)?);
            let mut unpacked = Vec::with_capacity(row);
            for _ in 0..height as usize * used {
                let length = lengths.number(size)?;
                unpack(file.take(length)?, row, &mut unpacked)?;
                planes.extend(unpacked.iter().step_by(bytes));
            }
        }
        _ => return Err(Error::Unreadable),
    }

    let plane = |channel: usize| &planes[channel * area..][..area];
    let alpha = |at: usize| {
        if used > colours {
            plane(colours)[at]
        } else {
            255
        }
    };
    let samples = (0..area).flat_map(|at| {
        let [red, green, blue] = match mode {
            RGB => [0, 1, 2].map(|channel| plane(channel)[at]),
            // The palette has all the reds first. Ink is written upside down: 255 is none.
            INDEXED => [0, 1, 2].map(|part| palette[part * 256 + usize::from(plane(0)[at])]),
            CMYK => [0, 1, 2].map(|channel| {
                let light = u16::from(plane(channel)[at]) * u16::from(plane(3)[at]);
                (light / 255) as u8
            }),
            _ => [plane(0)[at]; 3],
        };
        [red, green, blue, alpha(at)]
    });
    still::from_samples(width, height, 4, samples.collect())
}

/// PackBits: a byte says whether what follows is to be copied or repeated.
fn unpack(mut packed: &[u8], length: usize, unpacked: &mut Vec<u8>) -> Result<()> {
    unpacked.clear();
    while let [count, rest @ ..] = packed {
        packed = match count {
            0..=127 => {
                let count = usize::from(*count) + 1;
                let (copied, rest) = rest.split_at_checked(count).ok_or(Error::Unreadable)?;
                unpacked.extend(copied);
                rest
            }
            128 => rest,
            129..=255 => {
                let (&repeated, rest) = rest.split_first().ok_or(Error::Unreadable)?;
                unpacked.resize(unpacked.len() + 257 - usize::from(*count), repeated);
                rest
            }
        };
    }
    match unpacked.len() == length {
        true => Ok(()),
        false => Err(Error::Unreadable),
    }
}
