//! What one person gives another to start a conversation, as a QR code or as text.
//!
//! The form is `TACITA:` and then, in base32: a version, the destination, the
//! identity and the key package. A QR code stores uppercase letters and digits in
//! little space, so the same text suits both uses.
//! The key package travels in the invite, so the relay never sees it. It works
//! once, and therefore so does the invite.

use std::fmt;
use std::str::FromStr;

use data_encoding::BASE32_NOPAD;

use crate::device::Identity;
use crate::mailbox::Destination;
use crate::{Error, Result};

/// Lets people and programs recognise an invite.
const PREFIX: &str = "TACITA:";

/// First byte of every invite, so that the format can change.
const VERSION: u8 = 1;

/// Far more than an invite needs; limits what a hostile one can cost.
const MAX_LEN: usize = 16 * 1024;

/// An Ed25519 public key.
const IDENTITY_LEN: usize = 32;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Invite {
    /// Where to send the welcome message.
    pub destination: Destination,
    pub identity: Identity,
    pub key_package: Vec<u8>,
}

impl fmt::Display for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = [
            &[VERSION],
            self.destination.to_bytes().as_slice(),
            self.identity.as_bytes(),
            &self.key_package,
        ]
        .concat();
        write!(f, "{PREFIX}{}", BASE32_NOPAD.encode(&bytes))
    }
}

/// Accepts only the exact form that `Display` writes.
impl FromStr for Invite {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let text = text.strip_prefix(PREFIX).ok_or(Error::Malformed)?;
        if text.len() > MAX_LEN {
            return Err(Error::Malformed);
        }
        let bytes = BASE32_NOPAD
            .decode(text.as_bytes())
            .map_err(|_| Error::Malformed)?;
        let (&version, rest) = bytes.split_first().ok_or(Error::Malformed)?;
        if version != VERSION {
            return Err(Error::Unsupported);
        }
        let (destination, rest) = Destination::read_from(rest)?;
        let (identity, key_package) = rest
            .split_at_checked(IDENTITY_LEN)
            .ok_or(Error::Malformed)?;
        if key_package.is_empty() {
            return Err(Error::Malformed);
        }
        Ok(Self {
            destination,
            identity: Identity::from_bytes(identity),
            key_package: key_package.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::RelayAddress;
    use crate::mailbox::Mailbox;

    fn invite(host: &str) -> Invite {
        let relay = RelayAddress::new([1; 32], host).unwrap();
        Invite {
            destination: Mailbox::new(&relay).unwrap().destination().unwrap(),
            identity: Identity::from_bytes(&[2; IDENTITY_LEN]),
            key_package: vec![3; 300],
        }
    }

    fn text(bytes: &[u8]) -> String {
        format!("{PREFIX}{}", BASE32_NOPAD.encode(bytes))
    }

    #[test]
    fn invites_survive_the_round_trip() {
        let longest = format!("{}:65535", ["a"; 127].join("."));
        for host in ["relay.example", "10.0.0.7:8080", &longest] {
            let invite = invite(host);
            assert_eq!(invite.to_string().parse(), Ok(invite), "{host}");
        }
    }

    #[test]
    fn incomplete_invites_are_malformed() {
        let whole = invite("relay.example").to_string();
        let bytes = BASE32_NOPAD
            .decode(whole.strip_prefix(PREFIX).unwrap().as_bytes())
            .unwrap();
        // Everything before the key package, which is checked when it is used.
        for length in 0..=bytes.len() - 300 {
            let cut = text(&bytes[..length]).parse::<Invite>();
            assert_eq!(cut, Err(Error::Malformed), "{length}");
        }
        let mut newer = bytes;
        newer[0] = VERSION + 1;
        assert_eq!(text(&newer).parse::<Invite>(), Err(Error::Unsupported));

        for bad in [
            String::new(),
            whole.to_lowercase(),
            whole.replace(PREFIX, ""),
            format!("{whole}="),
            format!("{whole} "),
            text(&vec![VERSION; MAX_LEN]),
        ] {
            assert_eq!(bad.parse::<Invite>(), Err(Error::Malformed));
        }
    }
}
