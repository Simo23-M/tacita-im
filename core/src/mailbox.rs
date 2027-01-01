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
use rusqlite::{OptionalExtension as _, Row, params};

use crate::address::{QueueAddress, QueueId, RelayAddress};
use crate::device::CIPHERSUITE;
use crate::random::random_bytes;
use crate::store::Transaction;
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

impl Destination {
    /// The compact form used in invites: relay key, host length, host, queue, key.
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let relay = self.address.relay();
        let host = relay.host().as_bytes();
        // Names are limited to 253 characters, plus the port.
        let length = u16::try_from(host.len()).expect("a valid host is short");
        [
            relay.key().as_slice(),
            &length.to_be_bytes(),
            host,
            &self.address.queue().to_bytes(),
            &self.key,
        ]
        .concat()
    }

    /// Reads what [`Destination::to_bytes`] wrote and returns the bytes after it.
    pub(crate) fn read_from(bytes: &[u8]) -> Result<(Self, &[u8])> {
        let (relay_key, rest) = bytes.split_first_chunk().ok_or(Error::Malformed)?;
        let (length, rest) = rest.split_first_chunk().ok_or(Error::Malformed)?;
        let (host, rest) = rest
            .split_at_checked(u16::from_be_bytes(*length).into())
            .ok_or(Error::Malformed)?;
        let (queue, rest) = rest.split_first_chunk().ok_or(Error::Malformed)?;
        let (key, rest) = rest.split_first_chunk().ok_or(Error::Malformed)?;
        let host = std::str::from_utf8(host).map_err(|_| Error::Malformed)?;
        let relay = RelayAddress::new(*relay_key, host).map_err(|_| Error::Malformed)?;
        let destination = Self {
            address: QueueAddress::new(relay, QueueId::from_bytes(*queue)),
            key: *key,
        };
        Ok((destination, rest))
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

/// Proves to the relay that a queue is ours. The address alone, which contacts
/// know, only allows writing to it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ReadKey([u8; 16]);

impl ReadKey {
    pub fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for ReadKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReadKey(..)")
    }
}

/// A queue owned by this device, with the private key that opens its envelopes.
/// Each conversation gets its own, so that contacts cannot compare addresses.
pub struct Mailbox {
    address: QueueAddress,
    read_key: ReadKey,
    keys: HpkeKeyPair,
}

impl Mailbox {
    /// Creates a new queue address on `relay` and a key for it.
    pub fn new(relay: &RelayAddress) -> Result<Self> {
        let address = QueueAddress::new(relay.clone(), QueueId::random()?);
        let keys = RustCrypto::default()
            .derive_hpke_keypair(hpke(), &random_bytes::<KEY_LEN>()?)
            .map_err(|_| Error::Crypto("create mailbox key"))?;
        Ok(Self {
            address,
            read_key: ReadKey(random_bytes()?),
            keys,
        })
    }

    /// What [`Mailbox::from_secret`] needs.
    pub(crate) const SECRET_LEN: usize = 16 + 16 + KEY_LEN;

    /// The same address and keys for everyone who has the secret, which must be random.
    pub(crate) fn from_secret(relay: &RelayAddress, secret: &[u8]) -> Result<Self> {
        let parts = (|| {
            let (queue, rest) = secret.split_first_chunk()?;
            let (read_key, seed) = rest.split_first_chunk()?;
            Some((*queue, *read_key, seed))
        })();
        let (queue, read_key, seed) = parts.ok_or(Error::Crypto("read mailbox secret"))?;
        let keys = RustCrypto::default()
            .derive_hpke_keypair(hpke(), seed)
            .map_err(|_| Error::Crypto("create mailbox key"))?;
        Ok(Self {
            address: QueueAddress::new(relay.clone(), QueueId::from_bytes(queue)),
            read_key: ReadKey(read_key),
            keys,
        })
    }

    pub(crate) fn save(&self, db: &Transaction) -> Result<()> {
        db.sql.execute(
            "INSERT INTO mailboxes (queue, relay, read_key, private_key, public_key)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                self.address.queue().to_bytes(),
                self.address.relay().to_string(),
                self.read_key.0,
                &*self.keys.private,
                self.keys.public,
            ],
        )?;
        Ok(())
    }

    pub(crate) fn load(db: &Transaction, queue: QueueId) -> Result<Option<Self>> {
        let sql = "SELECT queue, relay, read_key, private_key, public_key
                   FROM mailboxes WHERE queue = ?1";
        db.sql
            .query_row(sql, [queue.to_bytes()], |row| Ok(Self::from_row(row)))
            .optional()?
            .transpose()
    }

    /// Every mailbox that this device receives on, oldest first.
    pub(crate) fn load_all(db: &Transaction) -> Result<Vec<Self>> {
        let sql = "SELECT queue, relay, read_key, private_key, public_key
                   FROM mailboxes WHERE NOT blocked AND restored IS NULL ORDER BY rowid";
        db.sql
            .prepare(sql)?
            .query_map([], |row| Ok(Self::from_row(row)))?
            .map(|mailbox| mailbox?)
            .collect()
    }

    fn from_row(row: &Row) -> Result<Self> {
        let queue = QueueId::from_bytes(row.get("queue")?);
        let relay: String = row.get("relay")?;
        Ok(Self {
            address: QueueAddress::new(read_relay(&relay)?, queue),
            read_key: ReadKey(row.get("read_key")?),
            keys: HpkeKeyPair {
                private: row.get::<_, Vec<u8>>("private_key")?.into(),
                public: row.get("public_key")?,
            },
        })
    }

    /// Forgets the mailbox and its keys, but notes that the relay must delete the
    /// queue: see [`RetiredQueue`].
    pub(crate) fn retire(self, db: &Transaction) -> Result<()> {
        let queue = self.address.queue().to_bytes();
        Self::delete_from_relay(db, queue)?;
        let sql = "DELETE FROM mailboxes WHERE queue = ?1";
        db.sql.execute(sql, [queue])?;
        Ok(())
    }

    /// Stops receiving, but keeps the chat. The relay must delete the queue, as in
    /// [`Mailbox::retire`].
    pub(crate) fn block(db: &Transaction, queue: QueueId) -> Result<()> {
        Self::delete_from_relay(db, queue.to_bytes())?;
        let sql = "UPDATE mailboxes SET blocked = 1 WHERE queue = ?1";
        db.sql.execute(sql, [queue.to_bytes()])?;
        Ok(())
    }

    /// It may be waiting already, if a chat is blocked and then deleted. That of a chat from
    /// a copy has never been there.
    fn delete_from_relay(db: &Transaction, queue: [u8; 16]) -> Result<()> {
        let sql = "INSERT OR IGNORE INTO retired (queue, relay, read_key)
                   SELECT queue, relay, read_key FROM mailboxes
                   WHERE queue = ?1 AND restored IS NULL";
        db.sql.execute(sql, [queue])?;
        Ok(())
    }

    pub fn read_key(&self) -> ReadKey {
        self.read_key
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

/// A queue that is no longer needed, until the relay has deleted it.
pub struct RetiredQueue {
    pub address: QueueAddress,
    pub read_key: ReadKey,
}

impl RetiredQueue {
    /// All of them, oldest first.
    pub(crate) fn load_all(db: &Transaction) -> Result<Vec<Self>> {
        db.sql
            .prepare("SELECT queue, relay, read_key FROM retired ORDER BY rowid")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .map(|row| {
                let (queue, relay, read_key): (_, String, _) = row?;
                Ok(Self {
                    address: QueueAddress::new(read_relay(&relay)?, QueueId::from_bytes(queue)),
                    read_key: ReadKey(read_key),
                })
            })
            .collect()
    }

    pub(crate) fn forget(db: &Transaction, queue: QueueId) -> Result<()> {
        let sql = "DELETE FROM retired WHERE queue = ?1";
        db.sql.execute(sql, [queue.to_bytes()])?;
        Ok(())
    }
}

/// Reads a relay address from the database.
fn read_relay(text: &str) -> Result<RelayAddress> {
    // Before ADR 0011 there was no key, and there is no safe way to add it now.
    if !text.contains('@') {
        return Err(Error::OldConversation);
    }
    text.parse().map_err(|_| Error::Damaged)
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

    fn relay() -> RelayAddress {
        RelayAddress::new([1; 32], "relay.example").unwrap()
    }

    #[test]
    fn a_relay_without_a_key_is_explained() {
        assert_eq!(read_relay("localhost:8080"), Err(Error::OldConversation));
        assert_eq!(read_relay("00@localhost:8080"), Err(Error::Damaged));
        assert_eq!(read_relay(&relay().to_string()), Ok(relay()));
    }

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
        let mailbox = Mailbox::new(&relay()).unwrap();
        let sealed = mailbox.destination().unwrap().seal(b"hello").unwrap();
        // Same key, different queue.
        let moved = Mailbox {
            address: QueueAddress::new(relay(), QueueId::random().unwrap()),
            read_key: mailbox.read_key,
            keys: mailbox.keys.clone(),
        };
        assert_eq!(moved.open(&sealed), Err(Error::Rejected));
        assert_eq!(mailbox.open(&sealed).unwrap(), b"hello");
    }
}
