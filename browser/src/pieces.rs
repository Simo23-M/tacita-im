//! Messages have any length, and packets do not. Each piece says how much of it counts,
//! because short ones are filled up so as not to tell their length.

use crate::Error;

/// Bytes of a message in a piece: the first says whether it is the last, and two how many
/// follow.
const HEADER: usize = 3;
const PIECE: usize = 16 * 1024;
const FILL: usize = 512;

/// The largest packet: a piece, what it is, and what the encryption adds.
pub const MAX_PACKET: usize = 1 + PIECE + 16;

/// The largest file that Tacita sends, and something more.
pub const MAX_MESSAGE: usize = 65 * 1024 * 1024;

/// At least one, also of nothing.
pub fn split(message: &[u8]) -> impl Iterator<Item = Vec<u8>> {
    const MOST: usize = PIECE - HEADER;
    let count = message.len().div_ceil(MOST).max(1);
    (0..count).map(move |at| {
        let rest = &message[at * MOST..];
        let part = &rest[..rest.len().min(MOST)];
        let length = u16::try_from(part.len()).expect("a piece is shorter");
        let last = u8::from(at + 1 == count);
        let mut piece = [&[last][..], &length.to_be_bytes(), part].concat();
        piece.resize(piece.len().next_multiple_of(FILL), 0);
        piece
    })
}

/// Puts the pieces together.
#[derive(Default)]
pub struct Assembler(Vec<u8>);

impl Assembler {
    /// Returns the message once it is whole.
    pub fn add(&mut self, piece: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        let (&[last @ (0 | 1), high, low], rest) =
            piece.split_first_chunk().ok_or(Error::Broken)?
        else {
            return Err(Error::Broken);
        };
        let length = usize::from(u16::from_be_bytes([high, low]));
        let part = rest.get(..length).ok_or(Error::Broken)?;
        if self.0.len() + length > MAX_MESSAGE {
            return Err(Error::TooLong);
        }
        self.0.extend(part);
        Ok((last == 1).then(|| std::mem::take(&mut self.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endless_messages_are_refused() {
        let mut assembler = Assembler::default();
        let mut piece = split(&vec![1; PIECE]).next().unwrap();
        assert_eq!(piece[0], 0, "not the last");
        let most = MAX_MESSAGE / (PIECE - HEADER);
        for _ in 0..most {
            assert_eq!(assembler.add(&piece), Ok(None));
        }
        assert_eq!(assembler.add(&piece), Err(Error::TooLong));
        piece[0] = 2;
        assert_eq!(assembler.add(&piece), Err(Error::Broken));
        assert_eq!(assembler.add(&[1, 0]), Err(Error::Broken));
        assert_eq!(assembler.add(&[1, 0, 2, 9]), Err(Error::Broken));
    }
}
