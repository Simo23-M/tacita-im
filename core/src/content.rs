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

#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Content {
    Text(String),
    /// Where the sender wants to receive messages of this conversation.
    ReplyAddress(Destination),
    /// The sender has deleted the chat and will not receive anything more.
    Closed,
}

impl Content {
    pub fn encode(&self) -> Vec<u8> {
        let (kind, data) = match self {
            Self::Text(text) => (TEXT, text.clone()),
            Self::ReplyAddress(address) => (REPLY_ADDRESS, address.to_string()),
            Self::Closed => (CLOSED, String::new()),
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
            _ => Err(Error::Unsupported),
        }
    }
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
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let mailbox = Mailbox::new(&relay).unwrap();
        check(Content::ReplyAddress(mailbox.destination().unwrap()));
    }

    #[test]
    fn bad_content_is_reported() {
        let error = |bytes: &[u8]| Content::decode(bytes).err();
        assert_eq!(error(b""), Some(Error::Malformed));
        assert_eq!(error(&[TEXT, 0xff]), Some(Error::Malformed));
        assert_eq!(error(&[REPLY_ADDRESS, b'x']), Some(Error::Malformed));
        assert_eq!(error(&[CLOSED, 0]), Some(Error::Malformed));
        assert_eq!(error(&[200, 1, 2]), Some(Error::Unsupported));
    }
}
