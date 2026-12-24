//! What one person gives another to start a conversation, as a link or QR code.
//!
//! The form is `<queue address>#<identity>.<key package>`, both in hexadecimal.
//! The key package travels in the invite, so the relay never sees it. It works
//! once, and therefore so does the invite.

use std::fmt;
use std::str::FromStr;

use crate::address::QueueAddress;
use crate::device::Identity;
use crate::{Error, Result, hex};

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
        hex::write(f, self.identity.as_bytes())?;
        f.write_str(".")?;
        hex::write(f, &self.key_package)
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
            identity: Identity::from_bytes(&read_field(identity)?),
            key_package: read_field(key_package)?,
        })
    }
}

/// Like [`hex::read`], but empty is not acceptable either.
fn read_field(text: &str) -> Result<Vec<u8>> {
    hex::read(text)
        .filter(|bytes| !bytes.is_empty())
        .ok_or(Error::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_invites_are_malformed() {
        const ADDRESS: &str = "tacita://relay.example/q/00112233445566778899aabbccddeeff";
        assert!(format!("{ADDRESS}#00.11").parse::<Invite>().is_ok());
        for secret in [
            "",
            "#",
            "#00",
            "#.00",
            "#00.",
            "#00.1",
            "#00.11.22",
            "#00.GG",
        ] {
            assert_eq!(
                format!("{ADDRESS}{secret}").parse::<Invite>(),
                Err(Error::Malformed),
                "{secret:?}"
            );
        }
        let too_long = format!("{ADDRESS}#00.{}", "00".repeat(MAX_LEN));
        assert_eq!(too_long.parse::<Invite>(), Err(Error::Malformed));
    }
}
