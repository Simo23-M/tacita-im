//! What gives a person their user back when they have lost every device. See ADR 0042.
//!
//! The [`RecoveryKey`] is written on paper. The relay keeps a [`Backup`] that only the key
//! opens, under a number that comes from it: neither is of use without the other.

use std::fmt;
use std::str::FromStr;

use crate::address::RelayAddress;
use crate::device::Secret;
use crate::hash::sha256;
use crate::nickname::{NameId, NameKey, Nickname};
use crate::random::random_bytes;
use crate::secret_box::{self, SealKey};
use crate::{Error, Result};

/// First byte of every backup, so that the format can change.
const VERSION: u8 = 1;
const DERIVE: &[u8] = b"tacita recovery v1";
const CHECK: &[u8] = b"tacita recovery check v1";

const KEY_LEN: usize = 16;
/// Backups have lengths that are multiples of this, so that they do not tell those of the
/// names inside.
const STEP: usize = 256;

/// Digits and letters, without those that look like another: I, L, O and U.
const SYMBOLS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Five bits each: 128 of the key, and 12 to notice mistakes.
const LETTERS: usize = 28;
const CHECK_BITS: u32 = 12;

/// Whoever has it can take the place of the person. Deliberately without `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryKey([u8; KEY_LEN]);

impl RecoveryKey {
    pub(crate) fn new() -> Result<Self> {
        random_bytes().map(Self)
    }

    pub(crate) fn secret(&self) -> &[u8] {
        &self.0
    }

    /// Where a relay keeps the backup.
    pub fn place(&self, relay: &RelayAddress) -> Result<NameId> {
        Ok(self.derive(relay)?.0)
    }

    pub(crate) fn derive(&self, relay: &RelayAddress) -> Result<(NameId, SealKey)> {
        secret_box::derive(relay, &self.0, DERIVE)
    }

    fn check(&self) -> Result<u128> {
        let hash = sha256(&[CHECK, &self.0].concat())?;
        let first = u16::from_be_bytes([hash[0], hash[1]]);
        Ok(u128::from(first >> (u16::BITS - CHECK_BITS)))
    }
}

/// In groups of four, to copy by hand.
impl fmt::Display for RecoveryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = u128::from_be_bytes(self.0);
        let check = self.check().map_err(|_| fmt::Error)?;
        for index in 0..LETTERS {
            if index > 0 && index % 4 == 0 {
                f.write_str("-")?;
            }
            // The last bits are those of the check: together they are more than 128.
            let after = 5 * (LETTERS - 1 - index) as u32;
            let value = match after.checked_sub(CHECK_BITS) {
                Some(after) => key >> after,
                None => (key << (CHECK_BITS - after)) | (check >> after),
            };
            write!(f, "{}", char::from(SYMBOLS[(value & 31) as usize]))?;
        }
        Ok(())
    }
}

/// Forgives spaces, small letters, and those that look like a digit.
impl FromStr for RecoveryKey {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let written = text.chars().filter(|c| !c.is_whitespace() && *c != '-');
        let values: Option<Vec<u128>> = written
            .map(|c| {
                let c = match c.to_ascii_uppercase() {
                    'O' => '0',
                    'I' | 'L' => '1',
                    c => c,
                };
                let value = SYMBOLS.iter().position(|&it| char::from(it) == c)?;
                Some(value as u128)
            })
            .collect();
        let values = values.ok_or(Error::InvalidRecovery)?;
        if values.len() != LETTERS {
            return Err(Error::InvalidRecovery);
        }
        let (mut key, mut check) = (0u128, 0);
        for (index, value) in values.into_iter().enumerate() {
            let after = 5 * (LETTERS - 1 - index) as u32;
            match after.checked_sub(CHECK_BITS) {
                Some(after) => key |= value << after,
                None => {
                    key |= value >> (CHECK_BITS - after);
                    check |= (value << after) & ((1 << CHECK_BITS) - 1);
                }
            }
        }
        let key = Self(key.to_be_bytes());
        match key.check()? == check {
            true => Ok(key),
            false => Err(Error::InvalidRecovery),
        }
    }
}

/// Everything that makes a person who they are for the others. Not their chats.
pub(crate) struct Backup {
    /// With which the relay holds this backup.
    pub key: NameKey,
    /// The identity.
    pub secret: Secret,
    /// The nickname, if it is on the same relay, and the keys with which it is held: the
    /// second is there while the first is being changed.
    pub nickname: Option<(Nickname, NameKey, Option<NameKey>)>,
    /// Of the profile. May be empty.
    pub name: String,
}

impl Backup {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut bytes = [
            &self.key.to_bytes()[..],
            &self.secret.private,
            &self.secret.public,
        ]
        .concat();
        let mut part = |part: &[u8]| {
            let length = u16::try_from(part.len()).map_err(|_| Error::TooLong)?;
            bytes.extend(length.to_be_bytes());
            bytes.extend(part);
            Ok::<_, Error>(())
        };
        let (name, keys) = match &self.nickname {
            Some((name, key, next)) => {
                let next = next.map(|next| next.to_bytes().to_vec());
                let keys = [&key.to_bytes()[..], &next.unwrap_or_default()].concat();
                (name.as_str(), keys)
            }
            None => ("", Vec::new()),
        };
        part(name.as_bytes())?;
        part(&keys)?;
        part(self.name.as_bytes())?;
        bytes.resize(bytes.len().next_multiple_of(STEP), 0);
        Ok(bytes)
    }

    pub fn seal(&self, key: &SealKey) -> Result<Vec<u8>> {
        secret_box::seal(key, VERSION, &self.encode()?)
    }

    /// Only whoever has the recovery key can have written it.
    pub fn open(bytes: &[u8], key: &SealKey) -> Result<Self> {
        let plain = secret_box::open(key, VERSION, bytes)?;
        let (key, rest) = plain.split_first_chunk().ok_or(Error::Malformed)?;
        let (private, rest) = rest.split_first_chunk().ok_or(Error::Malformed)?;
        let (public, rest) = rest.split_first_chunk().ok_or(Error::Malformed)?;
        let (nickname, rest) = read_part(rest)?;
        let (keys, rest) = read_part(rest)?;
        let (name, _padding) = read_part(rest)?;
        let nickname = match nickname {
            [] => None,
            name => {
                let name: Nickname = text(name)?.parse()?;
                let (key, next) = keys.split_first_chunk().ok_or(Error::Malformed)?;
                let next = match next {
                    [] => None,
                    next => Some(next.try_into().map_err(|_| Error::Malformed)?),
                };
                let next = next.map(NameKey::from_bytes);
                Some((name, NameKey::from_bytes(*key), next))
            }
        };
        Ok(Self {
            key: NameKey::from_bytes(*key),
            secret: Secret {
                private: *private,
                public: *public,
            },
            nickname,
            name: text(name)?.to_owned(),
        })
    }
}

fn read_part(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk().ok_or(Error::Malformed)?;
    let length = u16::from_be_bytes(*length).into();
    rest.split_at_checked(length).ok_or(Error::Malformed)
}

fn text(bytes: &[u8]) -> Result<&str> {
    std::str::from_utf8(bytes).map_err(|_| Error::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_survives_being_copied_by_hand() {
        for bytes in [[0; KEY_LEN], [255; KEY_LEN], random_bytes().unwrap()] {
            let key = RecoveryKey(bytes);
            let text = key.to_string();
            assert_eq!(text.len(), 34);
            assert!(text.split('-').all(|group| group.len() == 4));
            let careless = [
                text.clone(),
                text.to_lowercase().replace('-', " "),
                text.replace('0', "o").replace('1', "l"),
                format!("  {}\n", text.replace('-', "").replace('1', "I")),
            ];
            for text in careless {
                assert!(text.parse() == Ok(key.clone()));
            }
        }
    }

    #[test]
    fn mistakes_are_noticed() {
        let text = RecoveryKey([7; KEY_LEN]).to_string();
        let wrong = |text: &str| {
            assert!(text.parse::<RecoveryKey>().err() == Some(Error::InvalidRecovery));
        };
        // One letter instead of another, or two swapped.
        for index in (0..text.len()).filter(|index| index % 5 != 4) {
            let mut other = text.clone().into_bytes();
            other[index] = if other[index] == b'Z' { b'2' } else { b'Z' };
            wrong(std::str::from_utf8(&other).unwrap());
        }
        for text in [
            "",
            &text[1..],
            &format!("{text}0"),
            &text.replace('-', "U"),
            "è",
        ] {
            wrong(text);
        }
    }

    /// Changing it would make useless every key that someone has on paper.
    #[test]
    fn the_same_key_always_leads_to_the_same_place() {
        let key: RecoveryKey = "000G-40R4-0M30-E209-185G-R38E-1YSK".parse().unwrap();
        assert!(key.0 == std::array::from_fn(|index| index as u8));
        let relay = RelayAddress::new([1; 32], "one.example").unwrap();
        let place = key.place(&relay).unwrap().to_bytes();
        assert_eq!(crate::hex::text(&place), "83c9c7491215950318b03c4459117dd3");
    }

    #[test]
    fn a_backup_is_only_for_its_key() {
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let (key, other) = (RecoveryKey([1; KEY_LEN]), RecoveryKey([2; KEY_LEN]));
        let (place, seal) = key.derive(&relay).unwrap();
        assert!(place == key.place(&relay).unwrap() && place != other.place(&relay).unwrap());
        let elsewhere = RelayAddress::new([1; 32], "other.example").unwrap();
        assert!(place != key.place(&elsewhere).unwrap());

        let own = NameKey::from_bytes;
        let ann: Nickname = "ann".parse().unwrap();
        let mut lengths = Vec::new();
        for (nickname, name) in [
            (None, String::new()),
            (Some((ann.clone(), own([4; 16]), None)), "Ann".to_owned()),
            // The longest that there can be.
            (
                Some((
                    "a".repeat(32).parse().unwrap(),
                    own([4; 16]),
                    Some(own([5; 16])),
                )),
                crate::content::clean_name(&"🙂".repeat(500)),
            ),
        ] {
            let backup = Backup {
                key: own([3; 16]),
                secret: Secret {
                    private: [8; 32],
                    public: [9; 32],
                },
                nickname,
                name,
            };
            let bytes = backup.seal(&seal).unwrap();
            // What a relay accepts.
            assert!(bytes.len() <= 1024);
            lengths.push(bytes.len());
            let read = Backup::open(&bytes, &seal).unwrap();
            assert!(read.encode().unwrap() == backup.encode().unwrap());
            assert!(read.nickname == backup.nickname && read.name == backup.name);
            let theirs = Backup::open(&bytes, &other.derive(&relay).unwrap().1);
            assert_eq!(theirs.err(), Some(Error::Rejected));
            for length in 0..bytes.len() {
                assert!(Backup::open(&bytes[..length], &seal).is_err());
            }
        }
        assert_eq!(lengths[0], lengths[1]);
    }
}
