//! What someone sends to a [`PublicId`](crate::invite::PublicId). See ADR 0027.
//!
//! A request travels alone, before any conversation exists, so MLS cannot protect it. It is
//! sealed for the recipient like every envelope, and signed by the sender. The signature
//! covers the destination too: whoever receives a request cannot pass it on to someone
//! else as if it were for them.

use crate::device::{Device, SIGNATURE_LEN};
use crate::invite::Invite;
use crate::mailbox::Destination;
use crate::{Error, Result};

/// Longest text, in bytes. Whoever has more to say can write it in the chat.
pub const MAX_REQUEST: usize = 4 * 1024;
/// Far more than what `clean_name` leaves.
const MAX_NAME: usize = 1024;

/// First byte of every request, so that the format can change.
const VERSION: u8 = 1;
/// Separates this use of the identity key from any other. Changes with [`VERSION`].
const LABEL: &[u8] = b"tacita request v1";

pub(crate) struct Request {
    /// To answer with. Its identity is the sender's.
    pub invite: Invite,
    /// How the sender introduces themselves, or empty.
    pub name: String,
    pub text: String,
}

impl Request {
    /// Version, signature, then what it covers: length of the invite, invite, length of the
    /// name, name, text.
    pub fn encode(&self, device: &Device, to: &Destination) -> Result<Vec<u8>> {
        if self.text.len() > MAX_REQUEST || self.name.len() > MAX_NAME {
            return Err(Error::TooLong);
        }
        let mut body = Vec::new();
        for part in [&self.invite.to_bytes(), self.name.as_bytes()] {
            let length = u16::try_from(part.len()).map_err(|_| Error::TooLong)?;
            body.extend(length.to_be_bytes());
            body.extend(part);
        }
        body.extend(self.text.as_bytes());
        let signature = device.sign(&signed(to, &body))?;
        Ok([&[VERSION], signature.as_slice(), &body].concat())
    }

    /// Also returns what tells this request from any other by the same sender.
    pub fn decode(bytes: &[u8], to: &Destination) -> Result<(Self, [u8; 16])> {
        let (&version, rest) = bytes.split_first().ok_or(Error::Malformed)?;
        if version != VERSION {
            return Err(Error::Unsupported);
        }
        let (signature, body) = rest
            .split_first_chunk::<SIGNATURE_LEN>()
            .ok_or(Error::Malformed)?;
        let (invite, rest) = read_part(body)?;
        let (name, text) = read_part(rest)?;
        let invite = Invite::from_bytes(invite)?;
        if name.len() > MAX_NAME || text.len() > MAX_REQUEST {
            return Err(Error::Malformed);
        }
        invite.identity.check(&signed(to, body), signature)?;
        let read = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).map_err(|_| Error::Malformed);
        let request = Self {
            invite,
            name: read(name)?,
            text: read(text)?,
        };
        let mark = signature.first_chunk().ok_or(Error::Malformed)?;
        Ok((request, *mark))
    }
}

fn read_part(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk().ok_or(Error::Malformed)?;
    rest.split_at_checked(u16::from_be_bytes(*length).into())
        .ok_or(Error::Malformed)
}

fn signed(to: &Destination, body: &[u8]) -> Vec<u8> {
    let to = to.to_string();
    // The destination has no zero bytes, so nothing can be moved across the border.
    [LABEL, to.as_bytes(), &[0], body].concat()
}
