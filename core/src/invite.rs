//! What one person gives another to start a conversation, as a QR code or as text.
//!
//! The form is `TACITA:` and then, in base32: a version, the destination, the
//! identity and the key package. A QR code stores uppercase letters and digits in
//! little space, so the same text suits both uses.
//! The key package travels in the invite, so the relay never sees it. It works
//! once, and therefore so does the invite.
//!
//! A [`PublicId`] has the same form without the key package, and works for everyone. So has
//! a [`LinkCode`], for the devices of one person.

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

/// The same for public ids, so that one is never taken for an invite.
const PUBLIC_VERSION: u8 = 2;

/// The same for the codes that link a device.
const LINK_VERSION: u8 = 3;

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
        write!(f, "{PREFIX}{}", BASE32_NOPAD.encode(&self.to_bytes()))
    }
}

impl Invite {
    /// What the text form encodes.
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        [
            &[VERSION],
            self.destination.to_bytes().as_slice(),
            self.identity.as_bytes(),
            &self.key_package,
        ]
        .concat()
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let (destination, identity, key_package) = read(bytes, VERSION)?;
        if key_package.is_empty() {
            return Err(Error::Malformed);
        }
        Ok(Self {
            destination,
            identity,
            key_package: key_package.to_vec(),
        })
    }
}

/// Accepts only the exact form that `Display` writes.
impl FromStr for Invite {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        Self::from_bytes(&decode(text)?)
    }
}

/// Lets anyone who has it write to this device, as many times and as many people as they
/// are. Unlike an [`Invite`] it does not expire. See ADR 0027.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PublicId {
    /// Where to send requests.
    pub destination: Destination,
    pub identity: Identity,
}

impl fmt::Display for PublicId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = [
            &[PUBLIC_VERSION],
            self.destination.to_bytes().as_slice(),
            self.identity.as_bytes(),
        ]
        .concat();
        write!(f, "{PREFIX}{}", BASE32_NOPAD.encode(&bytes))
    }
}

/// Accepts only the exact form that `Display` writes.
impl FromStr for PublicId {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let bytes = decode(text)?;
        let (destination, identity, rest) = read(&bytes, PUBLIC_VERSION)?;
        if !rest.is_empty() {
            return Err(Error::Malformed);
        }
        Ok(Self {
            destination,
            identity,
        })
    }
}

/// Lets another device ask to be of the same person. Their first device shows it for a few
/// minutes, and has the last word. See ADR 0039.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LinkCode {
    /// Where the new device presents itself.
    pub destination: Destination,
    /// The first device, which is the identity of the person.
    pub person: Identity,
}

impl fmt::Display for LinkCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = [
            &[LINK_VERSION],
            self.destination.to_bytes().as_slice(),
            self.person.as_bytes(),
        ]
        .concat();
        write!(f, "{PREFIX}{}", BASE32_NOPAD.encode(&bytes))
    }
}

/// Accepts only the exact form that `Display` writes.
impl FromStr for LinkCode {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let bytes = decode(text)?;
        let (destination, person, rest) = read(&bytes, LINK_VERSION)?;
        if !rest.is_empty() {
            return Err(Error::Malformed);
        }
        Ok(Self {
            destination,
            person,
        })
    }
}

/// What a text that starts like ours can be, for whoever does not know which one it is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Code {
    Invite(Invite),
    PublicId(PublicId),
    Link(LinkCode),
}

impl Code {
    /// Finds the code in a longer text, such as the message it was sent with. Some programs
    /// break it into lines, so if possible everything after it is part of it.
    pub fn find(text: &str) -> Result<Self> {
        let start = text.find(PREFIX).ok_or(Error::Malformed)?;
        let words = || text[start..].split_whitespace();
        let whole = words().collect::<String>().parse();
        whole.or_else(|error| match words().next().map(str::parse) {
            Some(Ok(code)) => Ok(code),
            _ => Err(error),
        })
    }

    pub fn destination(&self) -> &Destination {
        match self {
            Self::Invite(invite) => &invite.destination,
            Self::PublicId(id) => &id.destination,
            Self::Link(code) => &code.destination,
        }
    }
}

impl FromStr for Code {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        match text.parse() {
            Err(Error::Unsupported) => {}
            invite => return invite.map(Self::Invite),
        }
        match text.parse() {
            Err(Error::Unsupported) => text.parse().map(Self::Link),
            id => id.map(Self::PublicId),
        }
    }
}

fn decode(text: &str) -> Result<Vec<u8>> {
    let text = text.strip_prefix(PREFIX).ok_or(Error::Malformed)?;
    if text.len() > MAX_LEN {
        return Err(Error::Malformed);
    }
    BASE32_NOPAD
        .decode(text.as_bytes())
        .map_err(|_| Error::Malformed)
}

/// Reads what invites and public ids have in common, and returns the bytes after it.
fn read(bytes: &[u8], expected: u8) -> Result<(Destination, Identity, &[u8])> {
    let (&version, rest) = bytes.split_first().ok_or(Error::Malformed)?;
    if version != expected {
        return Err(Error::Unsupported);
    }
    let (destination, rest) = Destination::read_from(rest)?;
    let (identity, rest) = rest
        .split_at_checked(IDENTITY_LEN)
        .ok_or(Error::Malformed)?;
    Ok((destination, Identity::from_bytes(identity), rest))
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
        newer[0] = PUBLIC_VERSION + 1;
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
