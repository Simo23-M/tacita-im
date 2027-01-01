//! What a message says besides its text or its file: for example, how long it lasts.
//!
//! To add something, add a field to [`Extras`] and a number below. Never reuse a number.
//! Whoever does not know a number ignores it, so what must not be ignored needs a kind of
//! [`Content`](crate::content::Content) of its own.

use std::num::NonZeroU32;

use crate::device::Identity;
use crate::wire::{Reader, Writer};
use crate::{Error, Result};

const LASTING: u8 = 0;
const FORWARDED: u8 = 1;
const MENTIONS: u8 = 2;

/// How many people one message can mention.
pub const MAX_MENTIONS: usize = 50;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Extras {
    /// For how many seconds it can be read, before it disappears from each device. See
    /// ADR 0044.
    pub lasting: Option<NonZeroU32>,
    /// Whoever sends it did not write it: it comes from another chat. Which one, it does not
    /// say.
    pub forwarded: bool,
    /// The members of the group that it calls by name, each once.
    pub mentions: Vec<Identity>,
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
        if self.forwarded {
            add(FORWARDED, &[]);
        }
        if !self.mentions.is_empty() {
            let mut people = Writer::default();
            for person in &self.mentions {
                people.bytes(person.as_bytes());
            }
            add(MENTIONS, &people.0);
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
            match number {
                LASTING => {
                    let seconds = data.try_into().map_err(|_| Error::Malformed)?;
                    let lasting = NonZeroU32::new(u32::from_be_bytes(seconds));
                    extras.lasting = Some(lasting.ok_or(Error::Malformed)?);
                }
                FORWARDED if data.is_empty() => extras.forwarded = true,
                FORWARDED => return Err(Error::Malformed),
                MENTIONS => extras.mentions = read_mentions(data)?,
                _ => {}
            }
        }
        match bytes {
            [] => Ok(extras),
            _ => Err(Error::Malformed),
        }
    }
}

fn read_mentions(data: &[u8]) -> Result<Vec<Identity>> {
    let mut data = Reader(data);
    let mut people = Vec::new();
    while !data.0.is_empty() {
        let person = data.identity()?;
        if people.len() == MAX_MENTIONS || people.contains(&person) {
            return Err(Error::Malformed);
        }
        people.push(person);
    }
    match people.is_empty() {
        true => Err(Error::Malformed),
        false => Ok(people),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_forwarded_and_who_is_mentioned_survive() {
        let person = |byte| Identity::from_bytes(&[byte; 32]);
        let extras = |people: Vec<Identity>| Extras {
            forwarded: true,
            mentions: people,
            ..Extras::default()
        };
        for people in [vec![], vec![person(1), person(2)]] {
            let extras = extras(people);
            assert!(Extras::decode(&extras.encode()) == Ok(extras));
        }
        let many = (0..=MAX_MENTIONS as u8).map(person).collect();
        for people in [vec![person(1), person(1)], many] {
            assert!(Extras::decode(&extras(people).encode()) == Err(Error::Malformed));
        }
        assert!(Extras::decode(&[1, 0, 1, 0]) == Err(Error::Malformed));
        assert!(Extras::decode(&[2, 0, 0]) == Err(Error::Malformed));
    }

    #[test]
    fn what_later_versions_add_is_ignored() {
        let extras = Extras {
            lasting: NonZeroU32::new(60),
            ..Extras::default()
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
