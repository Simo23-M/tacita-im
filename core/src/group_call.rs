//! What protects a call in a group, and the cameras of those who are in it. See ADR 0031
//! and 0034.
//!
//! No key travels. All the members compute the same one from the group's state, and another
//! after each change, so whoever is removed hears nothing more. Each device writes with a
//! key of its own derived from that.
//!
//! Since everyone knows every key, each packet is also signed. The device makes a pair of
//! signature keys for each call, and shows with its [`Identity`] that they are its own.
//! Otherwise a member with a modified app could speak in the place of another.

use std::collections::{HashMap, HashSet};

use openmls::prelude::OpenMlsCrypto as _;
use openmls_rust_crypto::RustCrypto;
use openmls_traits::types::{AeadType, HashType, SignatureScheme};

use crate::call::{RoomId, nonce};
use crate::device::{ConversationId, Device, Identity, SIGNATURE_LEN};
use crate::{Error, Result};

const SCHEME: SignatureScheme = SignatureScheme::ED25519;
pub(crate) const KEY_LEN: usize = 32;
/// An Ed25519 public key.
const PUBLIC_LEN: usize = 32;
const TAG_LEN: usize = 8;
/// The tag, the last byte of the epoch, and the number of the packet.
const HEADER_LEN: usize = TAG_LEN + 1 + 8;
const INTRODUCTION_LEN: usize = PUBLIC_LEN + PUBLIC_LEN + SIGNATURE_LEN;

/// More people than a group can have, even if they all come back many times. Without a
/// limit a member could fill the memory of the others.
const MOST_KNOWN: usize = 1024;

/// One participation in a call. Whoever leaves and comes back has another.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Tag([u8; TAG_LEN]);

impl Tag {
    /// It depends on the key, so that nobody can take that of another first.
    fn of(crypto: &RustCrypto, public: &[u8]) -> Result<Self> {
        let hash = crypto.hash(HashType::Sha2_256, public).ok();
        let tag = hash.and_then(|hash| hash.first_chunk().copied());
        tag.map(Self).ok_or(Error::Crypto("name a key"))
    }

    pub fn from_number(number: u64) -> Self {
        Self(number.to_be_bytes())
    }

    pub fn to_number(self) -> u64 {
        u64::from_be_bytes(self.0)
    }
}

/// What the members share in one epoch of the group. Deliberately without `Debug`.
pub struct GroupKey {
    pub(crate) epoch: u64,
    pub(crate) key: [u8; KEY_LEN],
    pub(crate) members: Vec<Identity>,
}

impl GroupKey {
    /// The key of a camera, in a room of its own.
    pub fn camera(&self, room: RoomId) -> Result<Self> {
        let info = [&b"tacita group camera v1"[..], &room.to_bytes()].concat();
        let key = RustCrypto::default()
            .hkdf_expand(HashType::Sha2_256, &self.key, &info, KEY_LEN)
            .map_err(|_| Error::Crypto("derive the key of a camera"))?;
        Ok(Self {
            epoch: self.epoch,
            key: key.as_slice().try_into().map_err(|_| Error::Damaged)?,
            members: self.members.clone(),
        })
    }

    fn of(&self, tag: Tag) -> Result<Vec<u8>> {
        let info = [&b"tacita group call v1"[..], &tag.0].concat();
        let key = RustCrypto::default()
            .hkdf_expand(HashType::Sha2_256, &self.key, &info, KEY_LEN)
            .map_err(|_| Error::Crypto("derive the key of a call"))?;
        Ok(key.as_slice().to_vec())
    }
}

/// Someone else in the call.
struct Known {
    identity: Identity,
    public: Vec<u8>,
    /// The lowest number that has not been read yet.
    expected: u64,
}

/// A packet that someone has really written.
#[derive(PartialEq, Eq, Debug)]
pub struct Opened {
    pub from: Tag,
    pub who: Identity,
    pub payload: Vec<u8>,
}

/// Encrypts and decrypts the packets of one participation in a call.
pub struct GroupCipher {
    crypto: RustCrypto,
    group: ConversationId,
    /// Where these packets go.
    room: RoomId,
    /// The room of the call, for which each has introduced themselves.
    call: RoomId,
    tag: Tag,
    us: Identity,
    private: Vec<u8>,
    introduction: Vec<u8>,
    /// The number of the next packet to write. It never starts again, whatever the key.
    next: u64,
    current: GroupKey,
    /// For those who have not seen the last change of the group yet.
    previous: Option<GroupKey>,
    known: HashMap<Tag, Known>,
    /// Those who left. Someone could send their packets again.
    gone: HashSet<Tag>,
}

impl GroupCipher {
    pub(crate) fn new(
        device: &Device,
        group: &ConversationId,
        room: RoomId,
        key: GroupKey,
    ) -> Result<Self> {
        let crypto = RustCrypto::default();
        let (private, public) = crypto
            .signature_key_gen(SCHEME)
            .map_err(|_| Error::Crypto("create the keys of a call"))?;
        let tag = Tag::of(&crypto, &public)?;
        let us = device.identity();
        let signature = device.sign(&introduces(group, room, &public))?;
        Ok(Self {
            crypto,
            group: group.clone(),
            room,
            call: room,
            tag,
            introduction: [&public, us.as_bytes(), &signature].concat(),
            us,
            private,
            next: 0,
            current: key,
            previous: None,
            known: HashMap::new(),
            gone: HashSet::new(),
        })
    }

    /// The same participation, for the packets of a camera, which have numbers and keys of
    /// their own. Nobody is known there until they introduce themselves again.
    pub fn camera(&self, room: RoomId) -> Result<Self> {
        let previous = self.previous.as_ref().map(|key| key.camera(room));
        Ok(Self {
            crypto: RustCrypto::default(),
            group: self.group.clone(),
            room,
            call: self.call,
            tag: self.tag,
            us: self.us.clone(),
            private: self.private.clone(),
            introduction: self.introduction.clone(),
            next: 0,
            current: self.current.camera(room)?,
            previous: previous.transpose()?,
            known: HashMap::new(),
            gone: HashSet::new(),
        })
    }

    /// How the others know this participation.
    pub fn tag(&self) -> Tag {
        self.tag
    }

    /// The group has changed. Returns who is no longer in the call, because they are not
    /// members any more.
    pub fn renew(&mut self, key: GroupKey) -> Vec<Tag> {
        if key.epoch <= self.current.epoch {
            return Vec::new();
        }
        let removed = |known: &Known| !key.members.contains(&known.identity);
        let tags: Vec<_> = (self.known.iter())
            .filter(|(_, known)| removed(known))
            .map(|(tag, _)| *tag)
            .collect();
        for &tag in &tags {
            self.forget(tag);
        }
        self.previous = Some(std::mem::replace(&mut self.current, key));
        tags
    }

    /// By now everyone has seen the last change.
    pub fn forget_previous(&mut self) {
        self.previous = None;
    }

    /// Someone has left. Nothing more is read from them, until they come back with another
    /// tag.
    pub fn forget(&mut self, tag: Tag) {
        if self.known.remove(&tag).is_some() {
            self.gone.insert(tag);
        }
    }

    /// Encrypts a packet for all. Whoever has just arrived understands only those that
    /// introduce this device too.
    pub fn seal(&mut self, payload: &[u8], introduce: bool) -> Result<Vec<u8>> {
        let epoch = [self.current.epoch as u8];
        let header = [&self.tag.0[..], &epoch, &self.next.to_be_bytes()].concat();
        let introduction = introduce.then_some(&self.introduction[..]);
        let mut content = vec![u8::from(introduce)];
        content.extend(introduction.unwrap_or_default());
        content.extend(payload);
        let signature = self
            .crypto
            .sign(SCHEME, &signed(self.room, &header, &content), &self.private)
            .map_err(|_| Error::Crypto("sign a packet of a call"))?;
        content.extend(signature);
        let sealed = self
            .crypto
            .aead_encrypt(
                AeadType::ChaCha20Poly1305,
                &self.current.of(self.tag)?,
                &content,
                &nonce(self.next),
                &header,
            )
            .map_err(|_| Error::Crypto("encrypt a packet of a call"))?;
        self.next += 1;
        Ok([header, sealed].concat())
    }

    /// Decrypts a packet, and finds out who wrote it. Fails if nobody known did, or if it is
    /// not newer than all those read before from them.
    pub fn open(&mut self, packet: &[u8]) -> Result<Opened> {
        let (header, sealed) = packet
            .split_first_chunk::<HEADER_LEN>()
            .ok_or(Error::Malformed)?;
        let (tag, rest) = header.split_first_chunk().ok_or(Error::Malformed)?;
        let (epoch, number) = rest.split_first().ok_or(Error::Malformed)?;
        let number = number.try_into().map_err(|_| Error::Malformed)?;
        let (tag, number) = (Tag(*tag), u64::from_be_bytes(number));
        // Its own, sent back by the relay.
        if tag == self.tag || self.gone.contains(&tag) {
            return Err(Error::Rejected);
        }
        let key = [Some(&self.current), self.previous.as_ref()]
            .into_iter()
            .flatten()
            .find(|key| key.epoch as u8 == *epoch)
            .ok_or(Error::Rejected)?;
        let content = self
            .crypto
            .aead_decrypt(
                AeadType::ChaCha20Poly1305,
                &key.of(tag)?,
                sealed,
                &nonce(number),
                header,
            )
            .map_err(|_| Error::Rejected)?;
        let (content, signature) = content
            .split_last_chunk::<SIGNATURE_LEN>()
            .ok_or(Error::Malformed)?;
        let (introduction, payload) = match content.split_first().ok_or(Error::Malformed)? {
            (0, payload) => (None, payload),
            (1, rest) => {
                let parts = rest.split_first_chunk::<INTRODUCTION_LEN>();
                let (introduction, payload) = parts.ok_or(Error::Malformed)?;
                (Some(introduction), payload)
            }
            _ => return Err(Error::Unsupported),
        };

        let new = match (self.known.get(&tag), introduction) {
            (Some(_), _) => None,
            (None, Some(introduction)) => Some(self.meet(tag, introduction)?),
            (None, None) => return Err(Error::Rejected),
        };
        let known = new.as_ref().or_else(|| self.known.get(&tag));
        let known = known.ok_or(Error::Rejected)?;
        if number < known.expected {
            return Err(Error::Rejected);
        }
        self.crypto
            .verify_signature(
                SCHEME,
                &signed(self.room, header, content),
                &known.public,
                signature,
            )
            .map_err(|_| Error::Rejected)?;

        // Only now: before, anyone in the group could have written it.
        let opened = Opened {
            from: tag,
            who: known.identity.clone(),
            payload: payload.to_vec(),
        };
        if let Some(new) = new {
            let before: Vec<_> = (self.known.iter())
                .filter(|(_, known)| known.identity == new.identity)
                .map(|(tag, _)| *tag)
                .collect();
            // Their program has started again.
            for tag in before {
                self.forget(tag);
            }
            self.known.insert(tag, new);
        }
        if let Some(known) = self.known.get_mut(&tag) {
            known.expected = number.checked_add(1).ok_or(Error::Rejected)?;
        }
        Ok(opened)
    }

    /// Checks that a member vouches for this tag.
    fn meet(&self, tag: Tag, introduction: &[u8; INTRODUCTION_LEN]) -> Result<Known> {
        let (public, rest) = introduction.split_at(PUBLIC_LEN);
        let (identity, signature) = rest.split_at(PUBLIC_LEN);
        let identity = Identity::from_bytes(identity);
        let signature = signature.try_into().map_err(|_| Error::Malformed)?;
        let expected = Tag::of(&self.crypto, public)? == tag
            && identity != self.us
            && self.current.members.contains(&identity)
            && self.known.len() + self.gone.len() < MOST_KNOWN;
        if !expected {
            return Err(Error::Rejected);
        }
        identity.check(&introduces(&self.group, self.call, public), signature)?;
        Ok(Known {
            identity,
            public: public.to_vec(),
            expected: 0,
        })
    }
}

/// What the identity of a device signs.
fn introduces(group: &ConversationId, room: RoomId, public: &[u8]) -> Vec<u8> {
    let label = b"tacita group call participant v1";
    // Everything has a fixed length, except for the last.
    [label, &room.to_bytes()[..], public, group.as_bytes()].concat()
}

/// What the keys of a call sign.
fn signed(room: RoomId, header: &[u8], content: &[u8]) -> Vec<u8> {
    let label = b"tacita group call packet v1";
    [label, &room.to_bytes()[..], header, content].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    struct Call {
        group: ConversationId,
        room: RoomId,
        members: Vec<Identity>,
    }

    impl Call {
        fn key(&self, epoch: u64) -> GroupKey {
            GroupKey {
                epoch,
                key: [epoch as u8; KEY_LEN],
                members: self.members.clone(),
            }
        }

        fn join(&self, store: &mut Store) -> GroupCipher {
            let key = self.key(1);
            store
                .transaction(|db| GroupCipher::new(&Device::open(db)?, &self.group, self.room, key))
                .unwrap()
        }
    }

    fn three() -> (Call, [Store; 3]) {
        let mut stores = [(); 3].map(|()| Store::in_memory().unwrap());
        let members = stores
            .each_mut()
            .map(|store| store.transaction(|db| Ok(Device::open(db)?.identity())));
        let call = Call {
            group: ConversationId::from_bytes(vec![7; 16]),
            room: RoomId::new().unwrap(),
            members: members.into_iter().map(Result::unwrap).collect(),
        };
        (call, stores)
    }

    fn error(result: Result<Opened>) -> Option<Error> {
        result.err()
    }

    #[test]
    fn a_camera_has_packets_of_its_own() {
        let (call, mut stores) = three();
        let [mut alice, mut bob, carol] = stores.each_mut().map(|it| call.join(it));
        let room = RoomId::new().unwrap();
        let mut shows = alice.camera(room).unwrap();
        let mut sees = bob.camera(room).unwrap();
        assert_eq!(shows.tag(), alice.tag());
        // Their packets have the same numbers, so they need other keys.
        let tag = alice.tag();
        assert_ne!(
            shows.current.of(tag).unwrap(),
            alice.current.of(tag).unwrap()
        );
        // The numbers of one do not disturb the other.
        let voice = alice.seal(b"voice", true).unwrap();
        let picture = shows.seal(b"picture", true).unwrap();
        let more = shows.seal(b"more", false).unwrap();
        assert_ne!(voice, picture);
        for (packet, payload) in [(&picture, &b"picture"[..]), (&more, b"more")] {
            let opened = sees.open(packet).unwrap();
            assert_eq!((opened.from, &opened.payload[..]), (alice.tag, payload));
            assert_eq!(opened.who, call.members[0]);
        }
        assert_eq!(bob.open(&voice).unwrap().payload, b"voice");
        // What is said in one place cannot be repeated in another.
        assert_eq!(error(bob.open(&more)), Some(Error::Rejected));
        let mut elsewhere = carol.camera(RoomId::new().unwrap()).unwrap();
        assert_eq!(error(elsewhere.open(&picture)), Some(Error::Rejected));

        // It follows the group, and the old key lasts as long as in the call.
        let late = shows.seal(b"late", false).unwrap();
        for cipher in [&mut shows, &mut sees] {
            cipher.renew(call.key(2).camera(room).unwrap());
        }
        bob.renew(call.key(2));
        let new = shows.seal(b"new", true).unwrap();
        assert_eq!(sees.open(&late).unwrap().payload, b"late");
        assert_eq!(sees.open(&new).unwrap().payload, b"new");
        let mut begins = bob.camera(room).unwrap();
        assert_eq!(begins.open(&picture).unwrap().payload, b"picture");
    }

    #[test]
    fn everyone_reads_everyone_once_introduced() {
        let (call, mut stores) = three();
        let [mut alice, mut bob, mut carol] = stores.each_mut().map(|it| call.join(it));
        let early = alice.seal(b"early", false).unwrap();
        assert_eq!(error(bob.open(&early)), Some(Error::Rejected));
        let hello = alice.seal(b"hello", true).unwrap();
        let more = alice.seal(b"more", false).unwrap();
        for reader in [&mut bob, &mut carol] {
            for (packet, payload) in [(&hello, &b"hello"[..]), (&more, b"more")] {
                let opened = reader.open(packet).unwrap();
                assert_eq!((opened.from, &opened.payload[..]), (alice.tag, payload));
                assert_eq!(opened.who, call.members[0]);
            }
            for old in [&hello, &more] {
                assert_eq!(error(reader.open(old)), Some(Error::Rejected));
            }
        }
        assert_eq!(error(alice.open(&more)), Some(Error::Rejected));
        for at in [0, TAG_LEN, HEADER_LEN - 1, HEADER_LEN, 200] {
            let mut altered = bob.seal(b"x", true).unwrap();
            altered[at] ^= 1;
            assert!(carol.open(&altered).is_err(), "{at}");
        }
        assert_eq!(error(bob.open(b"")), Some(Error::Malformed));
        assert!(carol.open(&bob.seal(b"x", true).unwrap()).is_ok());
    }

    #[test]
    fn a_member_cannot_speak_in_the_place_of_another() {
        let (call, mut stores) = three();
        let [mut alice, mut bob, mut mallory] = stores.each_mut().map(|it| call.join(it));
        let hello = alice.seal(b"hello", true).unwrap();
        bob.open(&hello).unwrap();
        // With her tag, and so with her key too.
        let own = std::mem::replace(&mut mallory.tag, alice.tag);
        mallory.next = 10;
        for introduce in [false, true] {
            let forged = mallory.seal(b"forged", introduce).unwrap();
            assert_eq!(error(bob.open(&forged)), Some(Error::Rejected));
        }
        // It did not disturb her either.
        let more = alice.seal(b"more", false).unwrap();
        assert!(bob.open(&more).is_ok());
        // With her introduction, for a tag of his own or for hers.
        mallory.introduction = alice.introduction.clone();
        for tag in [own, alice.tag] {
            mallory.tag = tag;
            let forged = mallory.seal(b"forged", true).unwrap();
            let mut dave = call.join(&mut stores[1]);
            assert_eq!(error(dave.open(&forged)), Some(Error::Rejected));
        }
        // With his own introduction, before anyone hears her.
        let mut mallory = call.join(&mut stores[2]);
        mallory.tag = alice.tag;
        let forged = mallory.seal(b"forged", true).unwrap();
        let mut dave = call.join(&mut stores[1]);
        assert_eq!(error(dave.open(&forged)), Some(Error::Rejected));
        let hello = alice.seal(b"hello", true).unwrap();
        assert!(dave.open(&hello).is_ok());
    }

    #[test]
    fn an_introduction_is_only_for_one_call_and_for_members() {
        let (mut call, mut stores) = three();
        let mut alice = call.join(&mut stores[0]);
        let hello = alice.seal(b"hello", true).unwrap();
        let mut bob = call.join(&mut stores[1]);
        bob.group = ConversationId::from_bytes(vec![8; 16]);
        assert_eq!(error(bob.open(&hello)), Some(Error::Rejected));
        // In another room the relay could repeat an old call.
        let room = std::mem::replace(&mut call.room, RoomId::new().unwrap());
        let mut elsewhere = call.join(&mut stores[1]);
        assert_eq!(error(elsewhere.open(&hello)), Some(Error::Rejected));
        call.room = room;
        call.members.remove(0);
        let mut bob = call.join(&mut stores[1]);
        assert_eq!(error(bob.open(&hello)), Some(Error::Rejected));
    }

    #[test]
    fn whoever_is_removed_is_neither_heard_nor_hears() {
        let (mut call, mut stores) = three();
        let [mut alice, mut bob, mut carol] = stores.each_mut().map(|it| call.join(it));
        for from in [&mut alice, &mut carol] {
            let hello = from.seal(b"hello", true).unwrap();
            bob.open(&hello).unwrap();
        }
        call.members.pop();
        assert_eq!(bob.renew(call.key(2)), [carol.tag]);
        // Alice has not seen the change yet.
        let old = alice.seal(b"old", false).unwrap();
        assert!(bob.open(&old).is_ok());
        for introduce in [false, true] {
            let packet = carol.seal(b"still here", introduce).unwrap();
            assert_eq!(error(bob.open(&packet)), Some(Error::Rejected));
        }
        let secret = bob.seal(b"secret", true).unwrap();
        assert_eq!(error(carol.open(&secret)), Some(Error::Rejected));
        assert_eq!(error(alice.open(&secret)), Some(Error::Rejected));
        alice.renew(call.key(2));
        assert!(alice.open(&bob.seal(b"now", true).unwrap()).is_ok());

        let late = alice.seal(b"new", false).unwrap();
        assert!(bob.open(&late).is_ok());
        // A change that is already known.
        assert!(bob.renew(call.key(1)).is_empty());
        assert_eq!(bob.current.epoch, 2);
        alice.current = call.key(1);
        let old = alice.seal(b"old", false).unwrap();
        bob.forget_previous();
        assert_eq!(error(bob.open(&old)), Some(Error::Rejected));
    }

    #[test]
    fn who_comes_back_takes_the_place_of_who_they_were() {
        let (call, mut stores) = three();
        let mut bob = call.join(&mut stores[1]);
        let mut before = call.join(&mut stores[0]);
        let old = [(); 2].map(|()| before.seal(b"old", true).unwrap());
        bob.open(&old[0]).unwrap();
        let mut after = call.join(&mut stores[0]);
        let hello = after.seal(b"back", true).unwrap();
        assert_eq!(bob.open(&hello).unwrap().who, call.members[0]);
        // The relay repeats what they said, to send them away.
        for packet in &old {
            assert_eq!(error(bob.open(packet)), Some(Error::Rejected));
        }
        assert!(bob.open(&after.seal(b"x", false).unwrap()).is_ok());
        bob.forget(after.tag);
        let ghost = after.seal(b"x", true).unwrap();
        assert_eq!(error(bob.open(&ghost)), Some(Error::Rejected));

        bob.gone
            .extend((0..MOST_KNOWN as u64).map(|n| Tag(n.to_be_bytes())));
        let hello = call.join(&mut stores[2]).seal(b"x", true).unwrap();
        assert_eq!(error(bob.open(&hello)), Some(Error::Rejected));
    }

    #[test]
    fn a_packet_is_not_much_larger_than_what_it_carries() {
        let (call, mut stores) = three();
        let mut alice = call.join(&mut stores[0]);
        assert_eq!(alice.seal(&[0; 160], false).unwrap().len(), 160 + 98);
        assert_eq!(alice.seal(&[], true).unwrap().len(), 98 + INTRODUCTION_LEN);
    }
}
