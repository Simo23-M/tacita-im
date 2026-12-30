//! What someone does with a message that is already in the chat. See ADR 0043.
//!
//! To add an act, add a variant to [`Act`] and a number below, and then what it does in
//! `client/acts.rs`. Never reuse a number. Older versions ignore those that they do not know.

use crate::poll::Choices;
use crate::{Error, Result};

const DELETE: u8 = 0;
const REACT: u8 = 1;
const EDIT: u8 = 2;
const VOTE: u8 = 3;

/// Longest reaction, in bytes. A family with everyone's skin tone takes 41.
const MAX_REACTION: usize = 64;

#[derive(Clone, PartialEq, Eq)]
pub enum Act {
    /// Whoever wrote it wants it to disappear for everyone.
    Delete,
    /// The author of the act answers it with an emoji, instead of the one before. Empty to
    /// take it back.
    React(String),
    /// Its author writes it again, for the n-th time: the last version wins, in whatever
    /// order they arrive.
    Edit(u32, String),
    /// The author of the act chooses among the answers of a poll, for the n-th time: as with
    /// edits, the last version wins. No choice takes it back.
    Vote(u32, Choices),
}

impl Act {
    pub(crate) fn encode(&self) -> Vec<u8> {
        match self {
            Self::Delete => vec![DELETE],
            Self::React(emoji) => [&[REACT], emoji.as_bytes()].concat(),
            Self::Edit(version, text) => {
                [&[EDIT], &version.to_be_bytes()[..], text.as_bytes()].concat()
            }
            Self::Vote(version, choices) => [
                &[VOTE],
                &version.to_be_bytes()[..],
                &choices.bits().to_be_bytes(),
            ]
            .concat(),
        }
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        let (kind, data) = bytes.split_first().ok_or(Error::Malformed)?;
        match *kind {
            DELETE if data.is_empty() => Ok(Self::Delete),
            DELETE => Err(Error::Malformed),
            REACT => {
                let emoji = std::str::from_utf8(data).map_err(|_| Error::Malformed)?;
                check_reaction(emoji)?;
                Ok(Self::React(emoji.to_owned()))
            }
            EDIT => {
                let (version, text) = data.split_first_chunk().ok_or(Error::Malformed)?;
                let version = u32::from_be_bytes(*version);
                let text = std::str::from_utf8(text).map_err(|_| Error::Malformed)?;
                match version {
                    // That is how it was at first.
                    0 => Err(Error::Malformed),
                    _ => Ok(Self::Edit(version, text.to_owned())),
                }
            }
            VOTE => {
                let (version, choices) = data.split_first_chunk().ok_or(Error::Malformed)?;
                let version = u32::from_be_bytes(*version);
                let choices = choices.try_into().map_err(|_| Error::Malformed)?;
                match version {
                    0 => Err(Error::Malformed),
                    _ => {
                        let choices = Choices::from_bits(u32::from_be_bytes(choices));
                        Ok(Self::Vote(version, choices))
                    }
                }
            }
            _ => Err(Error::Unsupported),
        }
    }
}

/// A reaction is not a way to write: only symbols, and short.
pub(crate) fn check_reaction(emoji: &str) -> Result<()> {
    let drawn = |c: char| {
        matches!(c,
            // © ® ‼ ⁉ ™ ℹ, arrows, clocks, signs and shapes.
            '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2100}'..='\u{2bff}'
            | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}' | '\u{1f000}'..='\u{1fbff}')
    };
    // Digits with a frame, and what joins or changes the symbols beside it.
    let beside = |c: char| {
        matches!(c, '#' | '*' | '0'..='9' | '\u{200d}' | '\u{20e3}' | '\u{fe0f}'
            | '\u{e0020}'..='\u{e007f}')
    };
    let framed = emoji.ends_with('\u{20e3}');
    let good = emoji.is_empty()
        || emoji.len() <= MAX_REACTION
            && emoji.chars().all(|c| drawn(c) || beside(c))
            && (framed || emoji.chars().any(drawn) && !emoji.contains(|c: char| c.is_ascii()));
    good.then_some(()).ok_or(Error::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acts_survive_a_round_trip() {
        for act in [
            Act::Delete,
            Act::React("👍🏽".into()),
            Act::React("".into()),
            Act::Edit(7, "così".into()),
            Act::Vote(2, Choices::new(&[0, 11]).unwrap()),
        ] {
            assert!(Act::decode(&act.encode()) == Ok(act));
        }
        assert!(Act::decode(&[]).err() == Some(Error::Malformed));
        assert!(Act::decode(&[DELETE, 1]).err() == Some(Error::Malformed));
        assert!(Act::decode(&[REACT, 0xff]).err() == Some(Error::Malformed));
        assert!(Act::decode(&[EDIT, 0, 0, 0]).err() == Some(Error::Malformed));
        assert!(Act::decode(&[EDIT, 0, 0, 0, 0, 65]).err() == Some(Error::Malformed));
        assert!(Act::decode(&[VOTE, 0, 0, 0, 0, 0, 0, 0, 1]).err() == Some(Error::Malformed));
        assert!(Act::decode(&[VOTE, 0, 0, 0, 1, 1]).err() == Some(Error::Malformed));
        assert!(Act::decode(&[99]).err() == Some(Error::Unsupported));
    }

    #[test]
    fn only_emoji_are_reactions() {
        for emoji in ["", "❤️", "👍", "👩🏽‍❤️‍💋‍👨🏿", "🇮🇹", "🏴󠁧󠁢󠁳󠁣󠁴󠁿", "1️⃣", "‼️", "㊗️"]
        {
            assert!(check_reaction(emoji).is_ok(), "{emoji}");
        }
        let long = "👍".repeat(17);
        for other in [
            "ok", "👍 ", "👍 sì", "\u{202e}", "\u{200d}", "7", "日本", "👍7", &long,
        ] {
            assert!(check_reaction(other).is_err(), "{other}");
        }
    }
}
