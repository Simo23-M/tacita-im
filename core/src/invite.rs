//! What one person gives another to start a conversation, as a link or QR code.
//!
//! The form is `<queue address>#<identity>.<key package>`, both in hexadecimal.
//! The key package travels in the invite, so the relay never sees it. It works
//! once, and therefore so does the invite.

use std::fmt;
use std::str::FromStr;

use crate::address::QueueAddress;
use crate::device::Identity;
use crate::{Error, Result};

/// Far more than a key package needs; limits what a hostile link can cost.
const MAX_LEN: usize = 16 * 1024;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Invite {
    /// Where to send the welcome message.
    pub address: QueueAddress,
    pub identity: Identity,
    pub key_package: Vec<u8>,
}

impl fmt::Display for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#", self.address)?;
        write_hex(f, self.identity.as_bytes())?;
        f.write_str(".")?;
        write_hex(f, &self.key_package)
    }
}

impl FromStr for Invite {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        if s.len() > MAX_LEN {
            return Err(Error::Malformed);
        }
        let (address, secret) = s.split_once('#').ok_or(Error::Malformed)?;
        let (identity, key_package) = secret.split_once('.').ok_or(Error::Malformed)?;
        Ok(Self {
            address: address.parse()?,
            identity: Identity::from_bytes(&read_hex(identity)?),
            key_package: read_hex(key_package)?,
        })
    }
}

fn write_hex(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    bytes.iter().try_for_each(|b| write!(f, "{b:02x}"))
}

fn read_hex(text: &str) -> Result<Vec<u8>> {
    fn digit(c: u8) -> Result<u8> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            _ => Err(Error::Malformed),
        }
    }
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if pairs.is_empty() || !rest.is_empty() {
        return Err(Error::Malformed);
    }
    pairs
        .iter()
        .map(|[high, low]| Ok(digit(*high)? << 4 | digit(*low)?))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip_and_rejection() {
        assert_eq!(read_hex("00ff1a"), Ok(vec![0, 255, 26]));
        for bad in ["", "0", "0g", "FF", "+1", "é"] {
            assert_eq!(read_hex(bad), Err(Error::Malformed), "{bad:?}");
        }
    }

    #[test]
    fn incomplete_invites_are_malformed() {
        for bad in ["", "tacita://relay.example", "x#", "x#00", "x#.00", "x#00."] {
            assert!(bad.parse::<Invite>().is_err(), "{bad:?}");
        }
    }
}
