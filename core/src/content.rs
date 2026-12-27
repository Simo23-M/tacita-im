//! What a message means once decrypted: one byte for the kind, then the data.
//!
//! To add a kind, add a variant to [`Content`] and a number below. The compiler
//! then points out `encode` and `client.rs`; `decode` needs a new arm too. Never
//! reuse a number.

use crate::mailbox::Destination;
use crate::{Error, Result};

const TEXT: u8 = 0;
const REPLY_ADDRESS: u8 = 1;
const CLOSED: u8 = 2;
const NAME: u8 = 3;

/// Longest name, in characters.
const MAX_NAME: usize = 60;

#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Content {
    Text(String),
    /// Where the sender wants to receive messages of this conversation.
    ReplyAddress(Destination),
    /// The sender has deleted the chat and will not receive anything more.
    Closed,
    /// How the sender wants to be called. Pass it through [`clean_name`].
    Name(String),
}

impl Content {
    pub fn encode(&self) -> Vec<u8> {
        let (kind, data) = match self {
            Self::Text(text) => (TEXT, text.clone()),
            Self::ReplyAddress(address) => (REPLY_ADDRESS, address.to_string()),
            Self::Closed => (CLOSED, String::new()),
            Self::Name(name) => (NAME, name.clone()),
        };
        let mut bytes = vec![kind];
        bytes.extend_from_slice(data.as_bytes());
        bytes
    }

    /// Fails with [`Error::Unsupported`] for a kind added by a later version.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let (kind, data) = bytes.split_first().ok_or(Error::Malformed)?;
        match *kind {
            TEXT => Ok(Self::Text(read_text(data)?.to_owned())),
            REPLY_ADDRESS => Ok(Self::ReplyAddress(read_text(data)?.parse()?)),
            CLOSED if data.is_empty() => Ok(Self::Closed),
            CLOSED => Err(Error::Malformed),
            NAME => Ok(Self::Name(read_text(data)?.to_owned())),
            _ => Err(Error::Unsupported),
        }
    }
}

/// A name that is safe to show in one line: short, and without the invisible characters
/// that could change how the text around it looks.
pub fn clean_name(name: &str) -> String {
    let invisible = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}'
            )
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
    };
    let visible: String = name.chars().filter(|&c| !invisible(c)).collect();
    let short: String = visible.trim().chars().take(MAX_NAME).collect();
    short.trim_end().to_owned()
}

fn read_text(data: &[u8]) -> Result<&str> {
    std::str::from_utf8(data).map_err(|_| Error::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::RelayAddress;
    use crate::mailbox::Mailbox;

    // `Content` has no `Debug`, so that a message cannot end up in a log.
    fn check(content: Content) {
        assert!(Content::decode(&content.encode()) == Ok(content));
    }

    #[test]
    fn every_kind_survives_a_round_trip() {
        check(Content::Text(String::new()));
        check(Content::Text("ciao 🤫".into()));
        check(Content::Closed);
        check(Content::Name("Zoë".into()));
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let mailbox = Mailbox::new(&relay).unwrap();
        check(Content::ReplyAddress(mailbox.destination().unwrap()));
    }

    #[test]
    fn names_are_made_safe_to_show() {
        assert_eq!(clean_name("  Zoë 👩‍🚀 "), "Zoë 👩‍🚀");
        assert_eq!(clean_name("Bob\n\u{202e}ecilA\u{200b}"), "BobecilA");
        assert_eq!(clean_name("\u{2066}\t \u{feff}"), "");
        assert_eq!(clean_name(&"é".repeat(100)), "é".repeat(60));
        let cut_at_a_space = format!("{} b", "a".repeat(59));
        assert_eq!(clean_name(&cut_at_a_space), "a".repeat(59));
    }

    #[test]
    fn bad_content_is_reported() {
        let error = |bytes: &[u8]| Content::decode(bytes).err();
        assert_eq!(error(b""), Some(Error::Malformed));
        assert_eq!(error(&[TEXT, 0xff]), Some(Error::Malformed));
        assert_eq!(error(&[REPLY_ADDRESS, b'x']), Some(Error::Malformed));
        assert_eq!(error(&[CLOSED, 0]), Some(Error::Malformed));
        assert_eq!(error(&[NAME, 0xff]), Some(Error::Malformed));
        assert_eq!(error(&[200, 1, 2]), Some(Error::Unsupported));
    }
}
