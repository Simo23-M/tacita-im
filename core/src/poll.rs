//! A question with some answers to choose from. See ADR 0046.

use crate::{Error, Result};

/// The fewest and the most answers.
const OPTIONS: std::ops::RangeInclusive<usize> = 2..=12;
/// Longest question and longest answer, in characters.
const MAX_QUESTION: usize = 300;
const MAX_OPTION: usize = 100;

/// Whether one answer or many can be chosen, in the first byte.
const ONE: u8 = 0;
const MANY: u8 = 1;

#[derive(Clone, PartialEq, Eq)]
pub struct Poll {
    question: String,
    options: Vec<String>,
    multiple: bool,
}

impl Poll {
    /// Without the spaces around each text. Fails with [`Error::TooLong`], or with
    /// [`Error::Malformed`] if something is empty, or there are not enough answers, or too
    /// many, or twice the same.
    pub fn new(question: &str, options: &[String], multiple: bool) -> Result<Self> {
        let question = question.trim();
        let options: Vec<_> = options.iter().map(|it| it.trim().to_owned()).collect();
        if question.chars().count() > MAX_QUESTION
            || options.iter().any(|it| it.chars().count() > MAX_OPTION)
        {
            return Err(Error::TooLong);
        }
        let repeated = |(n, it): (usize, &String)| options[..n].contains(it);
        if question.is_empty()
            || !OPTIONS.contains(&options.len())
            || options.iter().any(String::is_empty)
            || options.iter().enumerate().any(repeated)
        {
            return Err(Error::Malformed);
        }
        Ok(Self {
            question: question.to_owned(),
            options,
            multiple,
        })
    }

    pub fn question(&self) -> &str {
        &self.question
    }

    pub fn options(&self) -> &[String] {
        &self.options
    }

    /// Whether each person can choose more than one.
    pub fn multiple(&self) -> bool {
        self.multiple
    }

    /// Fails with [`Error::Rejected`] if nobody can choose this.
    pub(crate) fn check(&self, choices: Choices) -> Result<()> {
        let known = choices.0 >> self.options.len() == 0;
        let few = self.multiple || choices.0.count_ones() <= 1;
        (known && few).then_some(()).ok_or(Error::Rejected)
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = vec![if self.multiple { MANY } else { ONE }];
        for text in std::iter::once(&self.question).chain(&self.options) {
            let length = u16::try_from(text.len()).expect("each has a limit");
            out.extend(length.to_be_bytes());
            out.extend(text.as_bytes());
        }
        out
    }

    /// Fails with [`Error::Unsupported`] if perhaps a later version allows it.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        let (kind, mut rest) = bytes.split_first().ok_or(Error::Malformed)?;
        let multiple = match *kind {
            ONE => false,
            MANY => true,
            _ => return Err(Error::Unsupported),
        };
        let mut texts = Vec::new();
        while let Some((length, more)) = rest.split_first_chunk() {
            let split = more.split_at_checked(u16::from_be_bytes(*length).into());
            let (text, more) = split.ok_or(Error::Malformed)?;
            let text = std::str::from_utf8(text).map_err(|_| Error::Malformed)?;
            texts.push(text.to_owned());
            rest = more;
        }
        let ([question, options @ ..], []) = (&texts[..], rest) else {
            return Err(Error::Malformed);
        };
        match options.len() > *OPTIONS.end() {
            true => Err(Error::Unsupported),
            false => match Self::new(question, options, multiple) {
                Err(Error::TooLong) => Err(Error::Unsupported),
                poll => poll,
            },
        }
    }
}

/// Which answers someone has chosen: a bit for each, the first one the lowest.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Choices(u32);

impl Choices {
    /// By their places in [`Poll::options`]. Fails with [`Error::Rejected`] if there can be
    /// no such place.
    pub fn new(places: &[usize]) -> Result<Self> {
        let bit = |place: &usize| u32::try_from(*place).ok().and_then(|n| 1u32.checked_shl(n));
        let bits = places
            .iter()
            .try_fold(0, |all, place| Some(all | bit(place)?));
        bits.map(Self).ok_or(Error::Rejected)
    }

    pub fn has(self, place: usize) -> bool {
        Self::new(&[place]).is_ok_and(|one| self.0 & one.0 != 0)
    }

    pub(crate) fn bits(self) -> u32 {
        self.0
    }

    pub(crate) fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll(options: &[&str]) -> Result<Poll> {
        let options: Vec<_> = options.iter().map(ToString::to_string).collect();
        Poll::new(" Quando? ", &options, false)
    }

    #[test]
    fn it_needs_a_question_and_different_answers() {
        let good = poll(&["lunedì", " martedì"]).unwrap();
        assert_eq!(good.question(), "Quando?");
        assert_eq!(good.options()[1], "martedì");
        for bad in [&["a"][..], &["a", " "], &["a", "a "], &["a"; 13]] {
            assert!(poll(bad).err() == Some(Error::Malformed));
        }
        assert!(poll(&["a", &"b".repeat(101)]).err() == Some(Error::TooLong));
        let options = ["a".into(), "b".into()];
        assert!(Poll::new(" ", &options, true).is_err());
    }

    #[test]
    fn it_survives_a_round_trip() {
        let poll = poll(&["sì", "no"]).unwrap();
        let bytes = poll.encode();
        assert!(Poll::decode(&bytes) == Ok(poll));
        for end in 0..bytes.len() {
            assert!(Poll::decode(&bytes[..end]).is_err());
        }
        assert!(Poll::decode(&[&[9], &bytes[1..]].concat()).err() == Some(Error::Unsupported));
        let many: Vec<_> = (0..13).map(|n| n.to_string()).collect();
        let later = Poll {
            question: "?".into(),
            options: many,
            multiple: true,
        };
        assert!(Poll::decode(&later.encode()).err() == Some(Error::Unsupported));
    }

    #[test]
    fn only_what_is_there_can_be_chosen() {
        let one = poll(&["a", "b"]).unwrap();
        let many = Poll {
            multiple: true,
            ..one.clone()
        };
        let choose = |places: &[usize]| Choices::new(places).unwrap();
        assert!(one.check(choose(&[])).is_ok() && one.check(choose(&[1])).is_ok());
        assert!(one.check(choose(&[0, 1])).is_err() && many.check(choose(&[0, 1])).is_ok());
        assert!(many.check(choose(&[2])).is_err());
        assert!(Choices::new(&[32]).is_err());
        assert!(choose(&[1]).has(1) && !choose(&[1]).has(0) && !choose(&[1]).has(99));
    }
}
