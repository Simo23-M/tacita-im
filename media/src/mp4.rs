//! MP4 files, for videos and some recordings. Phones write in them where and when they were
//! made, and with what.
//!
//! What is not needed is overwritten where it is. Nothing moves, because a file says where
//! each piece begins, counting from its start.

use crate::{Error, Result};

/// Boxes that contain others and are needed.
const CONTAINERS: [&[u8; 4]; 7] = [
    b"moov", b"trak", b"mdia", b"minf", b"stbl", b"edts", b"dinf",
];
/// Boxes needed as they are.
const NEEDED: [&[u8; 4]; 19] = [
    b"ftyp", b"mdat", b"stsd", b"stts", b"stsc", b"stsz", b"stco", b"co64", b"stss", b"ctts",
    b"elst", b"vmhd", b"smhd", b"dref", b"sgpd", b"sbgp", b"sdtp", b"cslg", b"stz2",
];
/// How many boxes can be one inside the other.
const DEEPEST: usize = 6;

/// Leaves only what is needed to play one video track, one of sound, or both.
///
/// A file with other tracks is refused: phones keep the position there too, among the
/// pictures and the sound, where it cannot be told apart.
///
/// Tells whether there is a video.
pub(crate) fn clean(mut data: Vec<u8>) -> Result<(Vec<u8>, bool)> {
    if data.get(4..8) != Some(b"ftyp") {
        return Err(Error::Unreadable);
    }
    let mut tracks = Vec::new();
    clean_boxes(&mut data, DEEPEST, &mut tracks)?;
    tracks.sort_unstable();
    match tracks[..] {
        [Track::Sound] => Ok((data, false)),
        [Track::Video] | [Track::Sound, Track::Video] => Ok((data, true)),
        _ => Err(Error::Unreadable),
    }
}

/// Whether it is an MP4 file. The same container also holds photos, but without tracks.
pub(crate) fn is_mp4(data: &[u8]) -> bool {
    let mut rest = data;
    while let Ok((_, length)) = measure(rest) {
        if &rest[4..8] == b"moov" {
            return data.get(4..8) == Some(b"ftyp");
        }
        rest = &rest[length..];
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Track {
    Sound,
    Video,
    Other,
}

fn clean_boxes(mut rest: &mut [u8], depth: usize, tracks: &mut Vec<Track>) -> Result<()> {
    if depth == 0 {
        return Err(Error::Unreadable);
    }
    while !rest.is_empty() {
        let (header, length) = measure(rest)?;
        let (this, after) = rest.split_at_mut(length);
        rest = after;
        let (head, body) = this.split_at_mut(header);
        let name = &mut head[4..8];
        if CONTAINERS.iter().any(|&known| known == name) {
            clean_boxes(body, depth - 1, tracks)?;
        } else if name == b"mvhd" || name == b"tkhd" || name == b"mdhd" {
            forget_times(body)?;
        } else if name == b"hdlr" {
            tracks.push(forget_name(body)?);
        } else if name == b"moof" {
            // Written in pieces, each with its own list of what is where.
            return Err(Error::Unreadable);
        } else if !NEEDED.iter().any(|&known| known == name) {
            name.copy_from_slice(b"free");
            body.fill(0);
        }
    }
    Ok(())
}

/// How long the header of the first box is, and how long the box is with it.
fn measure(data: &[u8]) -> Result<(usize, usize)> {
    let short = data.first_chunk::<4>().ok_or(Error::Unreadable)?;
    let (header, length) = match u32::from_be_bytes(*short) {
        // Until the end of the file.
        0 => (8, data.len()),
        1 => {
            let long = data.get(8..16).and_then(<[u8]>::first_chunk::<8>);
            let long = u64::from_be_bytes(*long.ok_or(Error::Unreadable)?);
            (16, usize::try_from(long).map_err(|_| Error::Unreadable)?)
        }
        length => (8, usize::try_from(length).map_err(|_| Error::Unreadable)?),
    };
    if length < header || length > data.len() {
        return Err(Error::Unreadable);
    }
    Ok((header, length))
}

/// When it was made and changed, in seconds, right after the version and the flags.
fn forget_times(body: &mut [u8]) -> Result<()> {
    let length = match body.first() {
        Some(0) => 2 * 4,
        Some(1) => 2 * 8,
        _ => return Err(Error::Unreadable),
    };
    let times = body.get_mut(4..4 + length).ok_or(Error::Unreadable)?;
    times.fill(0);
    Ok(())
}

/// What a track is, and the name of the program that made it.
fn forget_name(body: &mut [u8]) -> Result<Track> {
    let track = match body.get(8..12) {
        Some(b"vide") => Track::Video,
        Some(b"soun") => Track::Sound,
        Some(_) => Track::Other,
        None => return Err(Error::Unreadable),
    };
    body[12..].fill(0);
    Ok(track)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_forgotten_in_both_versions() {
        for (version, length) in [(0, 8), (1, 16)] {
            let mut body = [9; 24];
            body[0] = version;
            forget_times(&mut body).unwrap();
            assert_eq!(body[4..4 + length], [0; 16][..length]);
            assert!(body[4 + length..].iter().all(|&byte| byte == 9));
        }
        assert!(forget_times(&mut [2; 24]).is_err());
        assert!(forget_times(&mut [1; 19]).is_err());
    }
}
