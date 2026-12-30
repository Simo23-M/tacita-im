//! What a message says besides its text or its file: for example, how long it lasts.
//!
//! To add something, add a field to [`Extras`] and a number below. Never reuse a number.
//! Whoever does not know a number ignores it, so what must not be ignored needs a kind of
//! [`Content`](crate::content::Content) of its own.

use std::num::NonZeroU32;

use crate::{Error, Result};

const LASTING: u8 = 0;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Extras {
    /// For how many seconds it can be read, before it disappears from each device. See
    /// ADR 0044.
    pub lasting: Option<NonZeroU32>,
}

impl Extras {
    /// Each with its number, in one byte, and its length, in two.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut add = |number: u8, data: &[u8]| {
            let length = u16::try_from(data.len()).expect("each has a limit");
            out.push(number);
            out.extend(length.to_be_bytes());
            out.extend(data);
        };
        if let Some(lasting) = self.lasting {
            add(LASTING, &lasting.get().to_be_bytes());
        }
        out
    }

    pub(crate) fn decode(mut bytes: &[u8]) -> Result<Self> {
        let mut extras = Self::default();
        let mut last = None;
        while let Some((&[number, high, low], rest)) = bytes.split_first_chunk() {
            let length = u16::from_be_bytes([high, low]);
            let split = rest.split_at_checked(length.into());
            let (data, rest) = split.ok_or(Error::Malformed)?;
            // In order, so that there is only one way to write them.
            if last.is_some_and(|last| last >= number) {
                return Err(Error::Malformed);
            }
            last = Some(number);
            bytes = rest;
            if number == LASTING {
                let seconds = data.try_into().map_err(|_| Error::Malformed)?;
                let lasting = NonZeroU32::new(u32::from_be_bytes(seconds));
                extras.lasting = Some(lasting.ok_or(Error::Malformed)?);
            }
        }
        match bytes {
            [] => Ok(extras),
            _ => Err(Error::Malformed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_later_versions_add_is_ignored() {
        let extras = Extras {
            lasting: NonZeroU32::new(60),
        };
        let bytes = extras.encode();
        assert_eq!(bytes, [0, 0, 4, 0, 0, 0, 60]);
        assert!(Extras::decode(&bytes) == Ok(extras.clone()));
        let later = [&bytes[..], &[200, 0, 1, 7]].concat();
        assert!(Extras::decode(&later) == Ok(extras));
        assert!(Extras::decode(&[]) == Ok(Extras::default()));
        for wrong in [
            &[0][..],
            &[0, 0],
            &[0, 0, 4, 0],
            &[0, 0, 4, 0, 0, 0, 0],
            &[0, 0, 1, 1],
            &[200, 0, 0, 0, 0, 4, 0, 0, 0, 60],
            &[200, 0, 0, 200, 0, 0],
        ] {
            assert!(Extras::decode(wrong) == Err(Error::Malformed), "{wrong:?}");
        }
    }
}
