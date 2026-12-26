//! What one person gives another to start a conversation, as a link or QR code.
//!
//! The form is `<destination>.<identity>.<key package>`, the last two in
//! hexadecimal.
//! The key package travels in the invite, so the relay never sees it. It works
//! once, and therefore so does the invite.

use std::fmt;
use std::str::FromStr;

use crate::device::Identity;
use crate::mailbox::Destination;
use crate::{Error, Result, hex};

/// Far more than a key package needs; limits what a hostile link can cost.
const MAX_LEN: usize = 16 * 1024;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Invite {
    /// Where to send the welcome message.
    pub destination: Destination,
    pub identity: Identity,
    pub key_package: Vec<u8>,
}

impl fmt::Display for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.", self.destination)?;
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
        // From the right, because the relay's name contains dots too.
        let (rest, key_package) = s.rsplit_once('.').ok_or(Error::Malformed)?;
        let (destination, identity) = rest.rsplit_once('.').ok_or(Error::Malformed)?;
        Ok(Self {
            destination: destination.parse()?,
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
    use crate::address::RelayAddress;
    use crate::mailbox::Mailbox;

    #[test]
    fn incomplete_invites_are_malformed() {
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let mailbox = Mailbox::new(&relay).unwrap();
        let start = mailbox.destination().unwrap().to_string();
        assert!(format!("{start}.00.11").parse::<Invite>().is_ok());
        for end in [
            "",
            ".",
            ".00",
            "..00",
            ".00.",
            ".00.1",
            ".00.11.22",
            ".00.GG",
        ] {
            assert!(
                format!("{start}{end}").parse::<Invite>().is_err(),
                "{end:?}"
            );
        }
        let too_long = format!("{start}.00.{}", "00".repeat(MAX_LEN));
        assert_eq!(too_long.parse::<Invite>(), Err(Error::Malformed));
    }
}
