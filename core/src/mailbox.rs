//! Hiding from the relay everything but the address.
//!
//! MLS protects contents, but leaves a group id readable in every message, and a
//! welcome looks different from a text. So each envelope is encrypted once more,
//! for the queue it goes to, with HPKE (RFC 9180). See ADR 0009.
//!
//! This layer does not say who sent an envelope: anyone who knows a destination
//! can write to it. Authenticating the sender is the job of MLS, inside.

use std::fmt;
use std::str::FromStr;

use openmls::prelude::{HpkeCiphertext, HpkeConfig, HpkeKeyPair, OpenMlsCrypto as _};
use openmls_rust_crypto::RustCrypto;

use crate::address::{QueueAddress, QueueId};
use crate::device::CIPHERSUITE;
use crate::random::random_bytes;
use crate::{Error, Result, hex};

/// First byte of every sealed message, so that the format can change.
const VERSION: u8 = 1;

/// Separates this use of HPKE from any other. Changes with [`VERSION`].
const INFO: &[u8] = b"tacita envelope v1";

/// X25519 public keys and HPKE's encapsulated keys have the same length.
const KEY_LEN: usize = 32;

/// Sealed messages are padded to a multiple of this. A welcome and a short text
/// both fit in one block, so they look the same.
pub const BLOCK: usize = 1024;

/// The true length, written before the message, as a big-endian `u32`.
const LENGTH_LEN: usize = 4;

/// Where to send a message and the key to seal it with. Safe to give to contacts.
///
/// As text: `<queue address>#<key in hexadecimal>`.
#[derive(Clone, PartialEq, Eq)]
pub struct Destination {
    address: QueueAddress,
    key: [u8; KEY_LEN],
}

impl Destination {
    pub fn address(&self) -> &QueueAddress {
        &self.address
    }

    /// Encrypts a message so that only the owner of the queue can read it. Sealing
    /// the same message twice gives unrelated results.
    pub fn seal(&self, message: &[u8]) -> Result<Vec<u8>> {
        let sealed = RustCrypto::default()
            .hpke_seal(
                hpke(),
                &self.key,
                INFO,
                &bound_to(&self.address),
                &pad(message)?,
            )
            .map_err(|_| Error::Crypto("seal envelope"))?;
        Ok([
            &[VERSION],
            sealed.kem_output.as_slice(),
            sealed.ciphertext.as_slice(),
        ]
        .concat())
    }
}

impl fmt::Debug for Destination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Destination(..)")
    }
}

impl fmt::Display for Destination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#", self.address)?;
        hex::write(f, &self.key)
    }
}

impl FromStr for Destination {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let (address, key) = text.split_once('#').ok_or(Error::Malformed)?;
        Ok(Self {
            address: address.parse()?,
            key: hex::read(key)
                .and_then(|bytes| bytes.try_into().ok())
                .ok_or(Error::Malformed)?,
        })
    }
}

/// A queue owned by this device, with the private key that opens its envelopes.
/// Each conversation gets its own, so that contacts cannot compare addresses.
pub struct Mailbox {
    address: QueueAddress,
    keys: HpkeKeyPair,
}

impl Mailbox {
    /// Creates a new queue address on `relay` and a key for it.
    pub fn new(relay: &str) -> Result<Self> {
        let address = QueueAddress::new(relay, QueueId::random()?)?;
        let keys = RustCrypto::default()
            .derive_hpke_keypair(hpke(), &random_bytes::<KEY_LEN>()?)
            .map_err(|_| Error::Crypto("create mailbox key"))?;
        Ok(Self { address, keys })
    }

    pub fn address(&self) -> &QueueAddress {
        &self.address
    }

    /// The public half, to give to a contact.
    pub fn destination(&self) -> Result<Destination> {
        Ok(Destination {
            address: self.address.clone(),
            key: self
                .keys
                .public
                .as_slice()
                .try_into()
                .map_err(|_| Error::Crypto("read mailbox key"))?,
        })
    }

    /// Decrypts what [`Destination::seal`] produced for this mailbox.
    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        let (&version, rest) = sealed.split_first().ok_or(Error::Malformed)?;
        if version != VERSION {
            return Err(Error::Unsupported);
        }
        let (kem_output, ciphertext) = rest.split_at_checked(KEY_LEN).ok_or(Error::Malformed)?;
        let sealed = HpkeCiphertext {
            kem_output: kem_output.into(),
            ciphertext: ciphertext.into(),
        };
        let padded = RustCrypto::default()
            .hpke_open(
                hpke(),
                &sealed,
                &self.keys.private,
                INFO,
                &bound_to(&self.address),
            )
            .map_err(|_| Error::Rejected)?;
        unpad(&padded)
    }
}

/// The same algorithms as the conversations inside.
fn hpke() -> HpkeConfig {
    CIPHERSUITE.hpke_config()
}

/// Authenticated along with the message, so that a sealed envelope is valid only
/// for the queue it was meant for.
fn bound_to(address: &QueueAddress) -> Vec<u8> {
    address.to_string().into_bytes()
}

fn pad(message: &[u8]) -> Result<Vec<u8>> {
    let length = u32::try_from(message.len()).map_err(|_| Error::Malformed)?;
    let mut padded = length.to_be_bytes().to_vec();
    padded.extend_from_slice(message);
    padded.resize(padded.len().next_multiple_of(BLOCK), 0);
    Ok(padded)
}

fn unpad(padded: &[u8]) -> Result<Vec<u8>> {
    let (length, rest) = padded
        .split_first_chunk::<LENGTH_LEN>()
        .ok_or(Error::Malformed)?;
    let length = usize::try_from(u32::from_be_bytes(*length)).map_err(|_| Error::Malformed)?;
    rest.get(..length)
        .map(<[u8]>::to_vec)
        .ok_or(Error::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_survives_a_round_trip_at_the_edges() {
        for length in [0, 1, BLOCK - 5, BLOCK - 4, BLOCK - 3, BLOCK, 5000] {
            let message = vec![7; length];
            let padded = pad(&message).unwrap();
            assert_eq!(padded.len() % BLOCK, 0);
            assert!(padded.len() < length + LENGTH_LEN + BLOCK);
            assert_eq!(unpad(&padded), Ok(message));
        }
    }

    #[test]
    fn a_false_length_is_malformed() {
        assert_eq!(unpad(&[]), Err(Error::Malformed));
        assert_eq!(unpad(&[0, 0, 0]), Err(Error::Malformed));
        assert_eq!(unpad(&[0, 0, 0, 2, 7]), Err(Error::Malformed));
        assert_eq!(unpad(&[0xff; 64]), Err(Error::Malformed));
    }

    #[test]
    fn an_envelope_moved_to_another_queue_is_rejected() {
        let mailbox = Mailbox::new("relay.example").unwrap();
        let sealed = mailbox.destination().unwrap().seal(b"hello").unwrap();
        // Same key, different queue.
        let moved = Mailbox {
            address: QueueAddress::new("relay.example", QueueId::random().unwrap()).unwrap(),
            keys: mailbox.keys.clone(),
        };
        assert_eq!(moved.open(&sealed), Err(Error::Rejected));
        assert_eq!(mailbox.open(&sealed).unwrap(), b"hello");
    }
}
