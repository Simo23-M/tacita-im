//! What protects a call between two people. See ADR 0028.
//!
//! The secret of a call travels in one message of their chat, so only those two have it,
//! and it is never saved. Everything else goes through a room on the relay, in packets that
//! the relay cannot read, change, repeat or tell from noise.

use openmls::prelude::OpenMlsCrypto as _;
use openmls_rust_crypto::RustCrypto;
use openmls_traits::types::{AeadType, HashType};

use crate::device::Identity;
use crate::random::random_bytes;
use crate::{Error, Result};

/// Where on the relay the two sides meet. Random, and used for one call only.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RoomId([u8; ROOM_LEN]);

const ROOM_LEN: usize = 16;

impl RoomId {
    pub fn new() -> Result<Self> {
        random_bytes().map(Self)
    }

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

/// The two sides of a call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Caller,
    Callee,
}

impl Side {
    pub fn other(self) -> Self {
        match self {
            Self::Caller => Self::Callee,
            Self::Callee => Self::Caller,
        }
    }

    fn number(self) -> u8 {
        match self {
            Self::Caller => 0,
            Self::Callee => 1,
        }
    }
}

const KEY_LEN: usize = 32;

/// The room and the key of one call. Deliberately without `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct CallSecret {
    room: RoomId,
    key: [u8; KEY_LEN],
}

impl CallSecret {
    pub fn new() -> Result<Self> {
        Ok(Self {
            room: RoomId::new()?,
            key: random_bytes()?,
        })
    }

    pub fn room(&self) -> RoomId {
        self.room
    }

    /// The room and the key for one device of whoever is called. With the same ones two
    /// devices would write different packets with the same nonces.
    pub(crate) fn for_device(&self, device: &Identity) -> Result<Self> {
        let info = [
            &b"tacita call device v1"[..],
            &self.room.0,
            device.as_bytes(),
        ]
        .concat();
        let bytes = RustCrypto::default()
            .hkdf_expand(HashType::Sha2_256, &self.key, &info, ROOM_LEN + KEY_LEN)
            .map_err(|_| Error::Crypto("derive a call for a device"))?;
        Self::decode(bytes.as_slice())
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        [&self.room.0[..], &self.key].concat()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        let (room, key) = bytes.split_first_chunk().ok_or(Error::Malformed)?;
        Ok(Self {
            room: RoomId(*room),
            key: key.try_into().map_err(|_| Error::Malformed)?,
        })
    }

    /// What `side` uses to write to the other and to read what it writes. Make it once for
    /// each call: a second one would use the same nonces again.
    pub fn cipher(&self, side: Side) -> Result<Cipher> {
        Ok(Cipher {
            crypto: RustCrypto::default(),
            ours: self.key_of(side)?,
            theirs: self.key_of(side.other())?,
            next: 0,
            expected: 0,
        })
    }

    /// Each side writes with a key of its own, so that its packets cannot come back to it
    /// as if they were the other's.
    fn key_of(&self, side: Side) -> Result<Vec<u8>> {
        let info = [&b"tacita call v1"[..], &[side.number()]].concat();
        let key = RustCrypto::default()
            .hkdf_expand(HashType::Sha2_256, &self.key, &info, KEY_LEN)
            .map_err(|_| Error::Crypto("derive the key of a call"))?;
        Ok(key.as_slice().to_vec())
    }
}

const COUNTER_LEN: usize = 8;
/// What encryption adds to a packet.
pub const PACKET_OVERHEAD: usize = COUNTER_LEN + 16;

/// Encrypts and decrypts the packets of one side of a call.
pub struct Cipher {
    crypto: RustCrypto,
    ours: Vec<u8>,
    theirs: Vec<u8>,
    /// The number of the next packet to write.
    next: u64,
    /// The lowest number that has not been read yet.
    expected: u64,
}

impl Cipher {
    /// Encrypts a packet, preceded by its number.
    pub fn seal(&mut self, packet: &[u8]) -> Result<Vec<u8>> {
        let number = self.next;
        let sealed = self
            .crypto
            .aead_encrypt(
                AeadType::ChaCha20Poly1305,
                &self.ours,
                packet,
                &nonce(number),
                &[],
            )
            .map_err(|_| Error::Crypto("encrypt a packet of a call"))?;
        self.next += 1;
        Ok([&number.to_be_bytes()[..], &sealed].concat())
    }

    /// Decrypts a packet of the other side, and returns its number too. Fails if it is not
    /// newer than all those read before: some may be missing, but none comes twice.
    pub fn open(&mut self, packet: &[u8]) -> Result<(u64, Vec<u8>)> {
        let (number, sealed) = packet.split_first_chunk().ok_or(Error::Malformed)?;
        let number = u64::from_be_bytes(*number);
        if number < self.expected {
            return Err(Error::Rejected);
        }
        let opened = self
            .crypto
            .aead_decrypt(
                AeadType::ChaCha20Poly1305,
                &self.theirs,
                sealed,
                &nonce(number),
                &[],
            )
            .map_err(|_| Error::Rejected)?;
        // Only now: anyone can write a number.
        self.expected = number.checked_add(1).ok_or(Error::Rejected)?;
        Ok((number, opened))
    }
}

pub(crate) fn nonce(number: u64) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce[4..].copy_from_slice(&number.to_be_bytes());
    nonce
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Cipher, Cipher) {
        let secret = CallSecret::new().unwrap();
        let cipher = |side| secret.cipher(side).unwrap();
        (cipher(Side::Caller), cipher(Side::Callee))
    }

    #[test]
    fn each_side_reads_the_other() {
        let (mut caller, mut callee) = pair();
        let packet = caller.seal(b"hello").unwrap();
        assert_eq!(packet.len(), 5 + PACKET_OVERHEAD);
        assert_eq!(callee.open(&packet), Ok((0, b"hello".to_vec())));
        let packet = callee.seal(b"hi").unwrap();
        assert_eq!(caller.open(&packet), Ok((0, b"hi".to_vec())));
        let packet = caller.seal(b"").unwrap();
        assert_eq!(callee.open(&packet), Ok((1, Vec::new())));
    }

    #[test]
    fn the_relay_can_only_lose_packets() {
        let (mut caller, mut callee) = pair();
        let packets: Vec<_> = (0..4).map(|n| caller.seal(&[n]).unwrap()).collect();
        assert_eq!(callee.open(&packets[1]), Ok((1, vec![1])));
        assert_eq!(callee.open(&packets[1]), Err(Error::Rejected), "repeated");
        assert_eq!(callee.open(&packets[0]), Err(Error::Rejected), "late");
        for at in [0, 7, COUNTER_LEN, packets[2].len() - 1] {
            let mut altered = packets[2].clone();
            altered[at] ^= 1;
            assert_eq!(callee.open(&altered), Err(Error::Rejected));
        }
        // None of these stops the true ones.
        assert_eq!(callee.open(&packets[3]), Ok((3, vec![3])));
        assert_eq!(callee.open(b"short"), Err(Error::Malformed));

        // Sent back to who wrote them.
        let mine = caller.seal(b"mine").unwrap();
        assert_eq!(caller.open(&mine), Err(Error::Rejected));
        // From another call.
        assert_eq!(pair().1.open(&mine), Err(Error::Rejected));
    }

    #[test]
    fn every_device_has_a_call_of_its_own() {
        let secret = CallSecret::new().unwrap();
        let of = |number| Identity::from_bytes(&[number; 32]);
        let (phone, pc) = (secret.for_device(&of(1)), secret.for_device(&of(2)));
        let (phone, pc) = (phone.unwrap(), pc.unwrap());
        assert!(phone == secret.for_device(&of(1)).unwrap());
        assert!(phone.room() != pc.room() && phone.room() != secret.room());
        let mut callers = [&phone, &pc, &secret].map(|it| it.cipher(Side::Caller).unwrap());
        let packets = callers.each_mut().map(|it| it.seal(b"hello").unwrap());
        let mut callee = pc.cipher(Side::Callee).unwrap();
        let read = packets.map(|packet| callee.open(&packet).is_ok());
        assert_eq!(read, [false, true, false]);
    }

    #[test]
    fn a_secret_survives_a_round_trip() {
        let secret = CallSecret::new().unwrap();
        let bytes = secret.encode();
        assert!(CallSecret::decode(&bytes) == Ok(secret.clone()));
        assert!(CallSecret::new().unwrap().room() != secret.room());
        for bad in [&bytes[1..], &bytes[..10], &[&bytes[..], &[0]].concat()] {
            assert!(CallSecret::decode(bad) == Err(Error::Malformed));
        }
        assert_eq!(bytes.len(), 48);
    }
}
