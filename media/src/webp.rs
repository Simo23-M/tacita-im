//! WebP files that move. They are copied piece by piece, because writing them again
//! would need an encoder that does not exist in Rust.

use crate::{Error, Result};

/// Which pieces are in the file, in the first byte of `VP8X`.
const HAS_ANIMATION: u8 = 0x02;
const HAS_ALPHA: u8 = 0x10;

/// Only the pieces needed to draw. `None` if it does not move.
pub(crate) fn clean(data: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut rest = data.get(12..).ok_or(Error::Unreadable)?;
    let mut kept = Vec::with_capacity(data.len());
    let mut animated = false;
    while let Some((header, after)) = rest.split_first_chunk::<8>() {
        let (name, length) = header.split_at(4);
        let length = u32::from_le_bytes(length.try_into().map_err(|_| Error::Unreadable)?);
        let length = usize::try_from(length).map_err(|_| Error::Unreadable)?;
        let body = after.get(..length).ok_or(Error::Unreadable)?;
        match name {
            b"VP8X" => {
                let (&flags, others) = body.split_first().ok_or(Error::Unreadable)?;
                animated = flags & HAS_ANIMATION != 0;
                kept.extend_from_slice(header);
                kept.push(flags & (HAS_ANIMATION | HAS_ALPHA));
                kept.extend_from_slice(others);
            }
            b"ANIM" | b"ANMF" => {
                kept.extend_from_slice(header);
                kept.extend_from_slice(body);
            }
            // A single picture, or something hidden.
            _ => {}
        }
        // Pieces have an even length.
        let padding = length % 2;
        if padding == 1 && matches!(name, b"VP8X" | b"ANIM" | b"ANMF") {
            kept.push(0);
        }
        rest = after.get(length + padding..).unwrap_or_default();
    }
    if !animated {
        return Ok(None);
    }
    let length = u32::try_from(kept.len() + 4).map_err(|_| Error::TooLarge)?;
    Ok(Some(
        [b"RIFF", &length.to_le_bytes()[..], b"WEBP", &kept].concat(),
    ))
}
