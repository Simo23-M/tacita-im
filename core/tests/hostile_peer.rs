//! What a contact with modified software could send. OpenMLS is used directly
//! here, because `TestDevice` cannot produce these messages.

mod common;

use common::TestDevice;
use openmls::prelude::tls_codec::{Deserialize as _, Serialize as _};
use openmls::prelude::*;
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;
use tacita_core::Error;
use tacita_core::device::{CIPHERSUITE, ConversationId};

struct Attacker {
    provider: OpenMlsRustCrypto,
    signer: SignatureKeyPair,
    capabilities: Capabilities,
}

impl Attacker {
    fn new() -> Self {
        Self {
            capabilities: Self::renewing(),
            provider: OpenMlsRustCrypto::default(),
            signer: SignatureKeyPair::new(CIPHERSUITE.signature_algorithm()).unwrap(),
        }
    }

    fn credential(&self) -> CredentialWithKey {
        CredentialWithKey {
            credential: BasicCredential::new(b"attacker".to_vec()).into(),
            signature_key: self.signer.public().into(),
        }
    }

    /// Says that it renews its keys, as Tacita does.
    fn renewing() -> Capabilities {
        Capabilities::builder()
            .extensions(vec![ExtensionType::Unknown(0xF7AC)])
            .build()
    }

    fn key_package(&self, suite: Ciphersuite) -> KeyPackage {
        let bundle = KeyPackage::builder()
            .build(suite, &self.provider, &self.signer, self.credential())
            .unwrap();
        bundle.key_package().clone()
    }

    /// Creates a group with these members and returns the welcome.
    fn invite(&self, id: &[u8], members: &[KeyPackage]) -> (MlsGroup, Vec<u8>) {
        let config = MlsGroupCreateConfig::builder()
            .ciphersuite(CIPHERSUITE)
            .use_ratchet_tree_extension(true)
            .max_past_epochs(1)
            .capabilities(self.capabilities.clone())
            .capabilities_policy(CapabilitiesPolicy::Widen)
            .build();
        let mut group = MlsGroup::new_with_group_id(
            &self.provider,
            &self.signer,
            &config,
            GroupId::from_slice(id),
            self.credential(),
        )
        .unwrap();
        let (_, welcome, _) = group
            .add_members(&self.provider, &self.signer, members)
            .unwrap();
        group.merge_pending_commit(&self.provider).unwrap();
        (group, welcome.tls_serialize_detached().unwrap())
    }
}

/// Reads a victim's key package the way an attacker would.
fn received(bytes: &[u8]) -> KeyPackage {
    let message = MlsMessageIn::tls_deserialize_exact(bytes).unwrap();
    let MlsMessageBodyIn::KeyPackage(key_package) = message.extract() else {
        panic!("not a key package");
    };
    key_package
        .validate(
            OpenMlsRustCrypto::default().crypto(),
            ProtocolVersion::Mls10,
        )
        .unwrap()
}

fn joined(id: &[u8]) -> (Attacker, MlsGroup, TestDevice, ConversationId) {
    joined_by(Attacker::new(), id)
}

fn joined_by(attacker: Attacker, id: &[u8]) -> (Attacker, MlsGroup, TestDevice, ConversationId) {
    let mut victim = TestDevice::new().unwrap();
    let key_package = received(&victim.key_package().unwrap());
    let (group, welcome) = attacker.invite(id, &[key_package]);
    let conversation = victim.join(&welcome).unwrap();
    (attacker, group, victim, conversation)
}

#[test]
fn a_hidden_third_member_is_refused() {
    let (attacker, accomplice) = (Attacker::new(), Attacker::new());
    let mut victim = TestDevice::new().unwrap();
    let members = [
        received(&victim.key_package().unwrap()),
        accomplice.key_package(CIPHERSUITE),
    ];
    let (_, welcome) = attacker.invite(b"group", &members);
    assert_eq!(victim.join(&welcome), Err(Error::Rejected));
}

#[test]
fn a_second_group_cannot_replace_a_conversation() {
    let (first, mut group, mut victim, conversation) = joined(b"same id");
    let key_package = received(&victim.key_package().unwrap());
    let (_, welcome) = Attacker::new().invite(b"same id", &[key_package]);
    assert_eq!(victim.join(&welcome), Err(Error::Rejected));

    // The original conversation still works, with the original peer.
    let peer = victim.peer(&conversation).unwrap();
    assert_eq!(peer.as_bytes(), first.signer.public());
    let message = group
        .create_message(&first.provider, &first.signer, b"hello")
        .unwrap()
        .tls_serialize_detached()
        .unwrap();
    assert_eq!(victim.decrypt(&conversation, &message).unwrap(), b"hello");
}

fn bytes(message: MlsMessageOut) -> Vec<u8> {
    message.tls_serialize_detached().unwrap()
}

/// Reads what the victim wrote, renewal included.
fn read(attacker: &Attacker, group: &mut MlsGroup, mut wire: &[u8]) -> Vec<u8> {
    loop {
        let message = MlsMessageIn::tls_deserialize(&mut wire).unwrap();
        let message = message.try_into_protocol_message().unwrap();
        let processed = group.process_message(&attacker.provider, message).unwrap();
        match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(message) => return message.into_bytes(),
            ProcessedMessageContent::StagedCommitMessage(commit) => group
                .merge_staged_commit(&attacker.provider, *commit)
                .unwrap(),
            _ => panic!("neither a message nor a renewal"),
        }
    }
}

fn say(attacker: &Attacker, group: &mut MlsGroup) -> Vec<u8> {
    let message = group.create_message(&attacker.provider, &attacker.signer, b"hello");
    bytes(message.unwrap())
}

/// Sends a commit followed by a message, as Tacita does, and checks that it is refused
/// without damage. `after_victim` says whether the victim renews its keys first, so
/// that it is the attacker's turn.
fn assert_refused(
    after_victim: bool,
    commit: impl FnOnce(&mut Attacker, &mut MlsGroup) -> CommitMessageBundle,
) {
    let (mut attacker, mut group, mut victim, conversation) = joined(b"group");
    if after_victim {
        let wire = victim.encrypt(&conversation, b"hello").unwrap();
        assert_eq!(read(&attacker, &mut group, &wire), b"hello");
    }
    let before = say(&attacker, &mut group);
    let peer = victim.peer(&conversation).unwrap();

    let commit = bytes(commit(&mut attacker, &mut group).into_commit());
    group.merge_pending_commit(&attacker.provider).unwrap();
    // Alone, and with a message that uses its keys.
    assert_eq!(victim.decrypt(&conversation, &commit), Err(Error::Rejected));
    let both = [commit, say(&attacker, &mut group)].concat();
    assert_eq!(victim.decrypt(&conversation, &both), Err(Error::Rejected));

    assert_eq!(victim.peer(&conversation).unwrap(), peer);
    assert_eq!(victim.decrypt(&conversation, &before).unwrap(), b"hello");
    victim.encrypt(&conversation, b"still here").unwrap();
}

fn self_update(attacker: &mut Attacker, group: &mut MlsGroup) -> CommitMessageBundle {
    let nothing_else = LeafNodeParameters::default();
    group
        .self_update(&attacker.provider, &attacker.signer, nothing_else)
        .unwrap()
}

#[test]
fn a_renewal_out_of_turn_is_refused() {
    assert_refused(false, self_update);
}

#[test]
fn a_renewal_cannot_add_a_member() {
    assert_refused(true, |attacker, group| {
        let accomplice = Attacker::new().key_package(CIPHERSUITE);
        let builder = group.commit_builder().propose_adds([accomplice]);
        let builder = builder.force_self_update(true);
        let builder = builder.load_psks(attacker.provider.storage()).unwrap();
        let (rand, crypto) = (attacker.provider.rand(), attacker.provider.crypto());
        let builder = builder.build(rand, crypto, &attacker.signer, |_| true);
        builder.unwrap().stage_commit(&attacker.provider).unwrap()
    });
}

#[test]
fn a_renewal_cannot_replace_the_identity() {
    assert_refused(true, |attacker, group| {
        let other = Attacker::new();
        let new = NewSignerBundle {
            signer: &other.signer,
            credential_with_key: other.credential(),
        };
        let nothing_else = LeafNodeParameters::default();
        let commit = group
            .self_update_with_new_signer(&attacker.provider, &attacker.signer, new, nothing_else)
            .unwrap();
        // So that the message after it is signed with the new key.
        attacker.signer = other.signer;
        commit
    });
}

#[test]
fn a_good_renewal_is_accepted() {
    // The same steps as above, to show that those fail for the right reason.
    let (mut attacker, mut group, mut victim, conversation) = joined(b"group");
    let wire = victim.encrypt(&conversation, b"hello").unwrap();
    assert_eq!(read(&attacker, &mut group, &wire), b"hello");
    let commit = bytes(self_update(&mut attacker, &mut group).into_commit());
    group.merge_pending_commit(&attacker.provider).unwrap();
    let message = group.create_message(&attacker.provider, &attacker.signer, b"new keys");
    let both = [commit, bytes(message.unwrap())].concat();
    assert_eq!(victim.decrypt(&conversation, &both).unwrap(), b"new keys");
}

#[test]
fn versions_that_do_not_renew_keys_are_still_understood() {
    let old = Attacker {
        capabilities: Capabilities::default(),
        ..Attacker::new()
    };
    let (old, mut group, mut new, conversation) = joined_by(old, b"group");
    for _ in 0..3 {
        let wire = new.encrypt(&conversation, b"hello").unwrap();
        // A single message and nothing else, or it could not read it.
        MlsMessageIn::tls_deserialize_exact(&wire).unwrap();
        assert_eq!(read(&old, &mut group, &wire), b"hello");
        let message = group.create_message(&old.provider, &old.signer, b"ciao");
        let wire = bytes(message.unwrap());
        assert_eq!(new.decrypt(&conversation, &wire).unwrap(), b"ciao");
    }
    assert_eq!(group.epoch().as_u64(), 1);
}

#[test]
fn another_ciphersuite_is_refused() {
    let attacker = Attacker::new();
    let mut victim = TestDevice::new().unwrap();
    let other = Ciphersuite::MLS_128_DHKEMX25519_CHACHA20POLY1305_SHA256_Ed25519;
    let key_package = MlsMessageOut::from(attacker.key_package(other))
        .tls_serialize_detached()
        .unwrap();
    let identity = tacita_core::device::Identity::from_bytes(attacker.signer.public());
    assert_eq!(
        victim.start_conversation(&identity, &key_package),
        Err(Error::Rejected)
    );
}

#[test]
fn a_device_cannot_talk_to_itself_or_read_its_own_messages() {
    let mut device = TestDevice::new().unwrap();
    let key_package = device.key_package().unwrap();
    let identity = device.identity();
    assert_eq!(
        device.start_conversation(&identity, &key_package),
        Err(Error::Rejected)
    );

    // A relay may send a message back to its author.
    let (.., mut victim, conversation) = joined(b"group");
    let own = victim.encrypt(&conversation, b"mine").unwrap();
    assert_eq!(victim.decrypt(&conversation, &own), Err(Error::Rejected));
}

/// Every copy of `bytes` with one byte changed.
fn altered(bytes: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    (0..bytes.len()).map(|index| {
        let mut copy = bytes.to_vec();
        copy[index] ^= 0x01;
        copy
    })
}

#[test]
fn changing_any_single_byte_is_detected_and_never_panics() {
    let (mut alice, mut bob) = (TestDevice::new().unwrap(), TestDevice::new().unwrap());
    let identity = bob.identity();
    let key_package = bob.key_package().unwrap();
    for bad in altered(&key_package) {
        assert!(alice.start_conversation(&identity, &bad).is_err());
    }

    let (conversation, welcome) = alice.start_conversation(&identity, &key_package).unwrap();
    for bad in altered(&welcome) {
        // A fresh device each time would be slow. Failing for lack of a key
        // package is fine too: the point is that nothing is ever accepted.
        assert!(bob.join(&bad).is_err());
    }

    let key_package = bob.key_package().unwrap();
    let (second, welcome) = alice.start_conversation(&identity, &key_package).unwrap();
    assert_ne!(conversation, second);
    bob.join(&welcome).unwrap();
    let message = alice.encrypt(&second, b"hello").unwrap();
    for bad in altered(&message) {
        assert!(bob.decrypt(&second, &bad).is_err());
    }
    assert_eq!(bob.decrypt(&second, &message).unwrap(), b"hello");
}
