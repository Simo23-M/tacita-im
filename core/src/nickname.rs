//! What a nickname leads to, and how it is kept on a relay. See ADR 0040.
//!
//! The relay never receives a nickname. It gets a number derived from it, and a record that
//! only those who know the nickname can open. Nicknames are short and can be guessed, so
//! this does not stop someone who tries them all: it stops whoever just looks.

use std::fmt;
use std::str::FromStr;

use openmls::prelude::OpenMlsCrypto as _;
use openmls_rust_crypto::RustCrypto;
use openmls_traits::types::{AeadType, HashType};

use crate::address::RelayAddress;
use crate::device::groups::Owner;
use crate::device::{Device, Identity, SIGNATURE_LEN};
use crate::invite::PublicId;
use crate::mailbox::Destination;
use crate::random::random_bytes;
use crate::{Error, Result};

const MIN_LEN: usize = 3;
const MAX_LEN: usize = 32;

/// First byte of every record, so that the format can change.
const VERSION: u8 = 1;
/// Separates this use of the identity key from any other. Changes with [`VERSION`].
const LABEL: &[u8] = b"tacita nickname v1";
const DERIVE: &[u8] = b"tacita nickname key v1";

const ID_LEN: usize = 16;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const IDENTITY_LEN: usize = 32;

/// A name that belongs to one person on each relay. Always in its only spelling: small
/// letters without accents, digits and `_`, beginning with a letter. With more alphabets
/// two different ones could look the same.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Nickname(String);

impl Nickname {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Nickname {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Forgives what people write around it: spaces, a `@`, capital letters.
impl FromStr for Nickname {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let text = text.trim();
        let name = text.strip_prefix('@').unwrap_or(text).to_ascii_lowercase();
        let allowed = |b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_');
        let valid = (MIN_LEN..=MAX_LEN).contains(&name.len())
            && name.starts_with(|c: char| c.is_ascii_lowercase())
            && name.bytes().all(allowed);
        match valid {
            true => Ok(Self(name)),
            false => Err(Error::InvalidNickname),
        }
    }
}

/// Under which number a relay keeps a nickname.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NameId([u8; ID_LEN]);

impl NameId {
    pub fn to_bytes(self) -> [u8; ID_LEN] {
        self.0
    }
}

/// Proves to the relay who holds a nickname. Deliberately without `Debug`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct NameKey([u8; ID_LEN]);

impl NameKey {
    pub(crate) fn new() -> Result<Self> {
        random_bytes().map(Self)
    }

    pub(crate) fn from_bytes(bytes: [u8; ID_LEN]) -> Self {
        Self(bytes)
    }

    pub fn to_bytes(self) -> [u8; ID_LEN] {
        self.0
    }
}

/// What the holder says to those who look for them.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Record {
    /// Where to write, on the same relay, and to which device.
    pub id: PublicId,
    /// Whose device it is, if it is not their first.
    pub owner: Option<Owner>,
}

impl Record {
    /// Seals the record for those who know the nickname. `device` is the one in it.
    pub fn seal(&self, device: &Device, relay: &RelayAddress, name: &Nickname) -> Result<Vec<u8>> {
        let owner = self.owner.as_ref();
        let owner = owner.map(|it| [it.person.as_bytes(), &it.signature[..]].concat());
        let body = [
            self.id.destination.to_bytes().as_slice(),
            self.id.identity.as_bytes(),
            owner.as_deref().unwrap_or_default(),
        ]
        .concat();
        let signature = device.sign(&signed(relay, name, &body))?;
        let plain = [&signature[..], &body].concat();
        let (_, key) = derive(relay, name)?;
        let nonce: [u8; NONCE_LEN] = random_bytes()?;
        let sealed = RustCrypto::default()
            .aead_encrypt(AeadType::ChaCha20Poly1305, &key, &plain, &nonce, &[VERSION])
            .map_err(|_| Error::Crypto("seal a nickname"))?;
        Ok([&[VERSION], &nonce[..], &sealed].concat())
    }

    /// Accepts only what a device has signed for this nickname on this relay.
    pub fn open(bytes: &[u8], relay: &RelayAddress, name: &Nickname) -> Result<Self> {
        let (&version, rest) = bytes.split_first().ok_or(Error::Malformed)?;
        if version != VERSION {
            return Err(Error::Unsupported);
        }
        let (nonce, sealed) = rest
            .split_first_chunk::<NONCE_LEN>()
            .ok_or(Error::Malformed)?;
        let (_, key) = derive(relay, name)?;
        let plain = RustCrypto::default()
            .aead_decrypt(AeadType::ChaCha20Poly1305, &key, sealed, nonce, &[VERSION])
            .map_err(|_| Error::Rejected)?;
        let (signature, body) = plain
            .split_first_chunk::<SIGNATURE_LEN>()
            .ok_or(Error::Malformed)?;
        let (destination, rest) = Destination::read_from(body)?;
        let (identity, rest) = rest
            .split_at_checked(IDENTITY_LEN)
            .ok_or(Error::Malformed)?;
        let identity = Identity::from_bytes(identity);
        identity.check(&signed(relay, name, body), signature)?;
        // Another one would learn the IP address of whoever writes (ADR 0007).
        if destination.address().relay() != relay {
            return Err(Error::OtherRelay);
        }
        let owner = match rest {
            [] => None,
            _ => {
                let (person, signature) = rest
                    .split_at_checked(IDENTITY_LEN)
                    .ok_or(Error::Malformed)?;
                let owner = Owner {
                    person: Identity::from_bytes(person),
                    signature: signature.try_into().map_err(|_| Error::Malformed)?,
                };
                owner.check(&identity)?;
                Some(owner)
            }
        };
        Ok(Self {
            id: PublicId {
                destination,
                identity,
            },
            owner,
        })
    }

    /// Whose nickname it is.
    pub fn person(&self) -> &Identity {
        match &self.owner {
            Some(owner) => &owner.person,
            None => &self.id.identity,
        }
    }
}

/// Where a relay keeps a nickname.
pub fn id(relay: &RelayAddress, name: &Nickname) -> Result<NameId> {
    Ok(derive(relay, name)?.0)
}

/// They differ from relay to relay, so that two relays cannot compare what they have.
fn derive(relay: &RelayAddress, name: &Nickname) -> Result<(NameId, [u8; KEY_LEN])> {
    let failed = |_| Error::Crypto("derive the place of a nickname");
    let crypto = RustCrypto::default();
    let secret = crypto
        .hkdf_extract(
            HashType::Sha2_256,
            relay.to_string().as_bytes(),
            name.0.as_bytes(),
        )
        .map_err(failed)?;
    let bytes = crypto
        .hkdf_expand(
            HashType::Sha2_256,
            secret.as_slice(),
            DERIVE,
            ID_LEN + KEY_LEN,
        )
        .map_err(failed)?;
    let (id, key) = bytes.as_slice().split_at(ID_LEN);
    Ok((
        NameId(id.try_into().expect("the length asked for")),
        key.try_into().expect("the length asked for"),
    ))
}

fn signed(relay: &RelayAddress, name: &Nickname, body: &[u8]) -> Vec<u8> {
    let relay = relay.to_string();
    // Neither has zero bytes, so nothing can be moved across the borders.
    [LABEL, relay.as_bytes(), &[0], name.0.as_bytes(), &[0], body].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mailbox::Mailbox;
    use crate::store::Store;

    fn relay(host: &str) -> RelayAddress {
        RelayAddress::new([1; 32], host).unwrap()
    }

    fn name(text: &str) -> Nickname {
        text.parse().unwrap()
    }

    #[test]
    fn a_nickname_has_one_spelling() {
        for text in ["ann_99", " @Ann_99 ", "ANN_99"] {
            assert_eq!(name(text).as_str(), "ann_99", "{text:?}");
        }
        let long = "a".repeat(33);
        for bad in [
            "", "@", "an", "9ann", "_ann", "ann b", "ann-b", "ánna", "аnna", "@@ann", &long,
        ] {
            assert_eq!(
                bad.parse::<Nickname>(),
                Err(Error::InvalidNickname),
                "{bad}"
            );
        }
        assert!("a".repeat(32).parse::<Nickname>().is_ok());
    }

    /// Changing it would lose every nickname already taken.
    #[test]
    fn its_place_never_changes() {
        let (one, two) = (relay("one.example"), relay("two.example"));
        let place = |relay, text| id(relay, &name(text)).unwrap().to_bytes();
        assert_eq!(place(&one, "ann"), place(&one, "Ann"));
        assert_ne!(place(&one, "ann"), place(&two, "ann"));
        assert_ne!(place(&one, "ann"), place(&one, "anna"));
        assert_eq!(
            crate::hex::text(&place(&one, "ann")),
            "d868670a4b4ef93e75fbfc140297136d"
        );
    }

    #[test]
    fn a_record_is_only_for_its_nickname_and_its_relay() {
        let mut store = Store::in_memory().unwrap();
        store
            .transaction(|db| {
                let device = Device::open(db)?;
                let (here, there) = (relay("one.example"), relay("two.example"));
                let record = |relay: &RelayAddress| {
                    Ok::<_, Error>(Record {
                        id: PublicId {
                            destination: Mailbox::new(relay)?.destination()?,
                            identity: device.identity(),
                        },
                        owner: None,
                    })
                };
                let mine = record(&here)?;
                let sealed = mine.seal(&device, &here, &name("ann"))?;
                assert!(sealed.len() < 512, "{}", sealed.len());
                assert!(Record::open(&sealed, &here, &name("ann"))? == mine);
                assert_eq!(*mine.person(), device.identity());
                for (relay, text) in [(&here, "bob"), (&there, "ann")] {
                    let opened = Record::open(&sealed, relay, &name(text)).err();
                    assert_eq!(opened, Some(Error::Rejected));
                }
                for at in 0..sealed.len() {
                    let mut altered = sealed.clone();
                    altered[at] ^= 1;
                    assert!(Record::open(&altered, &here, &name("ann")).is_err());
                    assert!(Record::open(&sealed[..at], &here, &name("ann")).is_err());
                }
                // It cannot lead to another relay, nor be of someone who has not signed.
                let elsewhere = record(&there)?.seal(&device, &here, &name("ann"))?;
                let opened = Record::open(&elsewhere, &here, &name("ann")).err();
                assert_eq!(opened, Some(Error::OtherRelay));
                let mut stolen = record(&here)?;
                stolen.id.identity = Identity::from_bytes(&[7; 32]);
                let stolen = stolen.seal(&device, &here, &name("ann"))?;
                assert!(Record::open(&stolen, &here, &name("ann")).is_err());
                let mut claimed = record(&here)?;
                claimed.owner = Some(Owner {
                    person: Identity::from_bytes(&[7; 32]),
                    signature: [0; SIGNATURE_LEN],
                });
                let claimed = claimed.seal(&device, &here, &name("ann"))?;
                assert!(Record::open(&claimed, &here, &name("ann")).is_err());
                Ok(())
            })
            .unwrap();
    }
}
