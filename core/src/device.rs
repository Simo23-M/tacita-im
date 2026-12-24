//! Encrypted 1:1 conversations with MLS.
//!
//! A device is one MLS member (see `docs/architecture.md`). All data goes in and
//! out as bytes, because it comes from and goes to an untrusted network. No other
//! module knows about OpenMLS.

use std::collections::HashMap;
use std::fmt;

use openmls::prelude::tls_codec::{Deserialize as _, Serialize as _};
use openmls::prelude::{
    BasicCredential, Ciphersuite, CredentialWithKey, KeyPackage, KeyPackageIn, MlsGroup,
    MlsGroupCreateConfig, MlsGroupJoinConfig, MlsMessageBodyIn, MlsMessageIn, MlsMessageOut,
    OpenMlsProvider as _, ProcessedMessageContent, ProtocolMessage, ProtocolVersion, StagedWelcome,
    Welcome,
};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;

use crate::{Error, Result};

/// See ADR 0001.
pub const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;

/// Plaintexts are padded to a multiple of this, to hide their exact length.
pub const PADDING: usize = 256;

/// Both devices of a 1:1 conversation. Multi-device support will change this.
const MEMBERS: usize = 2;

/// Cryptography, randomness and key storage for OpenMLS. This one keeps keys in
/// memory. Saving them to disk means changing this type.
type Provider = OpenMlsRustCrypto;

/// A device's public signature key. This is what a QR code carries.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Identity(Vec<u8>);

impl Identity {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Identity(..)")
    }
}

/// The MLS group id. Both sides of a conversation have the same one.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ConversationId(Vec<u8>);

impl ConversationId {
    fn of(group: &MlsGroup) -> Self {
        Self(group.group_id().to_vec())
    }
}

pub struct Device {
    provider: Provider,
    signer: SignatureKeyPair,
    conversations: HashMap<ConversationId, MlsGroup>,
}

impl Device {
    /// Creates a device with a new identity.
    pub fn new() -> Result<Self> {
        let signer = SignatureKeyPair::new(CIPHERSUITE.signature_algorithm())
            .map_err(|_| Error::Crypto("create signature keys"))?;
        Ok(Self {
            provider: Provider::default(),
            signer,
            conversations: HashMap::new(),
        })
    }

    pub fn identity(&self) -> Identity {
        Identity::from_bytes(self.signer.public())
    }

    /// Creates a single-use key package, which lets someone start a conversation
    /// with this device while it is offline.
    pub fn key_package(&mut self) -> Result<Vec<u8>> {
        // The private half stays in the provider's storage.
        let bundle = KeyPackage::builder()
            .build(CIPHERSUITE, &self.provider, &self.signer, self.credential())
            .map_err(|_| Error::Crypto("create key package"))?;
        encode(&bundle.key_package().clone().into())
    }

    /// Starts a conversation and returns the welcome message for the other side.
    ///
    /// The key package may come through someone hostile, so it must be valid *and*
    /// belong to `expected`, the identity read from the invite. Otherwise a third
    /// person could substitute their own.
    pub fn start_conversation(
        &mut self,
        expected: &Identity,
        key_package: &[u8],
    ) -> Result<(ConversationId, Vec<u8>)> {
        let key_package = decode_key_package(key_package)?
            .validate(self.provider.crypto(), ProtocolVersion::Mls10)
            .map_err(|_| Error::Rejected)?;
        if key_package.leaf_node().signature_key().as_slice() != expected.as_bytes() {
            return Err(Error::WrongIdentity);
        }
        if key_package.ciphersuite() != CIPHERSUITE || *expected == self.identity() {
            return Err(Error::Rejected);
        }

        let mut group = MlsGroup::new(
            &self.provider,
            &self.signer,
            &create_config(),
            self.credential(),
        )
        .map_err(|_| Error::Crypto("create group"))?;
        // The commit is for existing members, and there are none.
        let (_commit, welcome, _group_info) = group
            .add_members(&self.provider, &self.signer, &[key_package])
            .map_err(|_| Error::Crypto("add member"))?;
        group
            .merge_pending_commit(&self.provider)
            .map_err(|_| Error::Crypto("apply commit"))?;

        let welcome = encode(&welcome)?;
        Ok((self.remember(group), welcome))
    }

    /// Joins the conversation described by a welcome message.
    ///
    /// Any welcome addressed to one of this device's key packages uses that key
    /// package up, even if it is then rejected.
    pub fn join(&mut self, welcome: &[u8]) -> Result<ConversationId> {
        let welcome = decode_welcome(welcome)?;
        let staged = StagedWelcome::new_from_welcome(&self.provider, &join_config(), welcome, None)
            .map_err(|_| Error::Rejected)?;
        // Without this check a third device could listen in unnoticed.
        if staged.members().count() != MEMBERS {
            return Err(Error::Rejected);
        }
        let group = staged
            .into_group(&self.provider)
            .map_err(|_| Error::Rejected)?;
        Ok(self.remember(group))
    }

    /// The identity of the other device in the conversation.
    pub fn peer(&self, conversation: &ConversationId) -> Result<Identity> {
        let group = self
            .conversations
            .get(conversation)
            .ok_or(Error::UnknownConversation)?;
        group
            .members()
            .find(|member| member.index != group.own_leaf_index())
            .map(|member| Identity(member.signature_key))
            .ok_or(Error::Crypto("find the other member"))
    }

    pub fn encrypt(&mut self, conversation: &ConversationId, plaintext: &[u8]) -> Result<Vec<u8>> {
        let group = self
            .conversations
            .get_mut(conversation)
            .ok_or(Error::UnknownConversation)?;
        let message = group
            .create_message(&self.provider, &self.signer, plaintext)
            .map_err(|_| Error::Crypto("encrypt"))?;
        encode(&message)
    }

    /// Decrypts a message. Accepts application messages only: changes to the
    /// group are [`Error::Rejected`] until multi-device exists.
    pub fn decrypt(&mut self, conversation: &ConversationId, message: &[u8]) -> Result<Vec<u8>> {
        let group = self
            .conversations
            .get_mut(conversation)
            .ok_or(Error::UnknownConversation)?;
        let processed = group
            .process_message(&self.provider, decode_protocol_message(message)?)
            .map_err(|_| Error::Rejected)?;
        match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(message) => Ok(message.into_bytes()),
            // Nothing has been applied yet, so dropping it leaves the group as it was.
            _ => Err(Error::Rejected),
        }
    }

    /// How this device presents itself in MLS. The credential repeats the key,
    /// so that it reveals no name or other personal data.
    fn credential(&self) -> CredentialWithKey {
        CredentialWithKey {
            credential: BasicCredential::new(self.signer.to_public_vec()).into(),
            signature_key: self.signer.public().into(),
        }
    }

    fn remember(&mut self, group: MlsGroup) -> ConversationId {
        let id = ConversationId::of(&group);
        self.conversations.insert(id.clone(), group);
        id
    }
}

fn create_config() -> MlsGroupCreateConfig {
    MlsGroupCreateConfig::builder()
        .ciphersuite(CIPHERSUITE)
        .padding_size(PADDING)
        // Puts the member list inside the encrypted welcome.
        .use_ratchet_tree_extension(true)
        .build()
}

fn join_config() -> MlsGroupJoinConfig {
    MlsGroupJoinConfig::builder().padding_size(PADDING).build()
}

fn encode(message: &MlsMessageOut) -> Result<Vec<u8>> {
    message
        .tls_serialize_detached()
        .map_err(|_| Error::Crypto("encode message"))
}

/// Reads exactly one MLS message, with nothing after it.
fn decode(bytes: &[u8]) -> Result<MlsMessageIn> {
    MlsMessageIn::tls_deserialize_exact(bytes).map_err(|_| Error::Malformed)
}

fn decode_key_package(bytes: &[u8]) -> Result<KeyPackageIn> {
    match decode(bytes)?.extract() {
        MlsMessageBodyIn::KeyPackage(key_package) => Ok(key_package),
        _ => Err(Error::Malformed),
    }
}

fn decode_welcome(bytes: &[u8]) -> Result<Welcome> {
    match decode(bytes)?.extract() {
        MlsMessageBodyIn::Welcome(welcome) => Ok(welcome),
        _ => Err(Error::Malformed),
    }
}

fn decode_protocol_message(bytes: &[u8]) -> Result<ProtocolMessage> {
    decode(bytes)?
        .try_into_protocol_message()
        .map_err(|_| Error::Malformed)
}
