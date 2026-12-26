//! Encrypted 1:1 conversations with MLS.
//!
//! A device is one MLS member (see `docs/architecture.md`). All data goes in and
//! out as bytes, because it comes from and goes to an untrusted network. No other
//! module uses MLS.
//!
//! The output still shows a group id and its true length. It must be sealed
//! before it leaves the device: see [`mailbox`](crate::mailbox).
//!
//! Nothing is kept in memory between calls. Each one reads the state from the
//! database and writes it back in the caller's transaction, so if that is undone,
//! everything here is too.

use std::fmt;

use openmls::prelude::tls_codec::{Deserialize as _, Serialize as _};
use openmls::prelude::{
    BasicCredential, Ciphersuite, CreationFromExternalError, CredentialWithKey, GroupId,
    KeyPackage, KeyPackageIn, LeafNodeLifetimePolicy, MlsGroup, MlsGroupCreateConfig,
    MlsGroupJoinConfig, MlsMessageBodyIn, MlsMessageIn, MlsMessageOut, OpenMlsProvider,
    ProcessMessageError, ProcessedMessageContent, ProtocolMessage, ProtocolVersion, StagedWelcome,
    Welcome, WelcomeError,
};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::RustCrypto;
use openmls_sqlite_storage::{Codec, SqliteStorageProvider};
use openmls_traits::storage::StorageProvider as _;
use rusqlite::{Connection, OptionalExtension as _};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::store::Transaction;
use crate::{Error, Result};

/// See ADR 0001.
pub const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;

/// Both devices of a 1:1 conversation. Multi-device support will change this.
const MEMBERS: usize = 2;

/// Cryptography, randomness and key storage for OpenMLS.
struct Provider<'a> {
    crypto: RustCrypto,
    storage: SqliteStorageProvider<Json, &'a Connection>,
}

impl<'a> OpenMlsProvider for Provider<'a> {
    type CryptoProvider = RustCrypto;
    type RandProvider = RustCrypto;
    type StorageProvider = SqliteStorageProvider<Json, &'a Connection>;

    fn storage(&self) -> &Self::StorageProvider {
        &self.storage
    }

    fn crypto(&self) -> &RustCrypto {
        &self.crypto
    }

    fn rand(&self) -> &RustCrypto {
        &self.crypto
    }
}

/// How OpenMLS state is written in the database. Changing it would make existing
/// databases unreadable.
#[derive(Default)]
pub(crate) struct Json;

impl Codec for Json {
    type Error = serde_json::Error;

    fn to_vec<T: Serialize>(value: &T) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(value)
    }

    fn from_slice<T: DeserializeOwned>(slice: &[u8]) -> serde_json::Result<T> {
        serde_json::from_slice(slice)
    }
}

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

    pub(crate) fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// The device whose keys and conversations are in the database.
pub struct Device<'a> {
    provider: Provider<'a>,
    signer: SignatureKeyPair,
}

impl<'a> Device<'a> {
    /// Loads the device, or creates one with a new identity if there is none.
    pub fn open(db: &'a Transaction) -> Result<Self> {
        let provider = Provider {
            crypto: RustCrypto::default(),
            storage: SqliteStorageProvider::new(&db.sql),
        };
        let scheme = CIPHERSUITE.signature_algorithm();
        let sql = "SELECT identity FROM device";
        let identity: Option<Vec<u8>> = db.sql.query_row(sql, [], |row| row.get(0)).optional()?;
        let signer = match identity {
            Some(identity) => SignatureKeyPair::read(&provider.storage, &identity, scheme)
                .ok_or(Error::Damaged)?,
            None => {
                let signer = SignatureKeyPair::new(scheme)
                    .map_err(|_| Error::Crypto("create signature keys"))?;
                signer.store(&provider.storage)?;
                let sql = "INSERT INTO device (identity) VALUES (?1)";
                db.sql.execute(sql, [signer.public()])?;
                signer
            }
        };
        Ok(Self { provider, signer })
    }

    pub fn identity(&self) -> Identity {
        Identity::from_bytes(self.signer.public())
    }

    /// Creates a single-use key package, which lets someone start a conversation
    /// with this device while it is offline.
    pub fn key_package(&self) -> Result<Vec<u8>> {
        // The private half stays in the provider's storage.
        let bundle = KeyPackage::builder()
            .build(CIPHERSUITE, &self.provider, &self.signer, self.credential())
            .map_err(|_| Error::Crypto("create key package"))?;
        encode(&bundle.key_package().clone().into())
    }

    /// Forgets the private half of a key package that nobody has used.
    pub fn delete_key_package(&self, key_package: &[u8]) -> Result<()> {
        // It must also work long after the key package has expired.
        let any_age = LeafNodeLifetimePolicy::Skip;
        let reference = decode_key_package(key_package)?
            .validate_with_lifetime_policy(self.provider.crypto(), ProtocolVersion::Mls10, any_age)
            .map_err(|_| Error::Damaged)?
            .hash_ref(self.provider.crypto())
            .map_err(|_| Error::Crypto("find key package"))?;
        Ok(self.provider.storage().delete_key_package(&reference)?)
    }

    /// Forgets a conversation and all its keys.
    pub fn delete_conversation(&self, conversation: &ConversationId) -> Result<()> {
        Ok(self.group(conversation)?.delete(self.provider.storage())?)
    }

    /// Starts a conversation and returns the welcome message for the other side.
    ///
    /// The key package may come through someone hostile, so it must be valid *and*
    /// belong to `expected`, the identity read from the invite. Otherwise a third
    /// person could substitute their own.
    pub fn start_conversation(
        &self,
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
        Ok((ConversationId::of(&group), welcome))
    }

    /// Joins the conversation described by a welcome message, using up the key
    /// package it was made for.
    pub fn join(&self, welcome: &[u8]) -> Result<ConversationId> {
        let welcome = decode_welcome(welcome)?;
        let staged = StagedWelcome::new_from_welcome(
            &self.provider,
            &MlsGroupJoinConfig::default(),
            welcome,
            None,
        )
        .map_err(welcome_error)?;
        // Without this check a third device could listen in unnoticed.
        if staged.members().count() != MEMBERS {
            return Err(Error::Rejected);
        }
        let group = staged.into_group(&self.provider).map_err(welcome_error)?;
        Ok(ConversationId::of(&group))
    }

    /// The identity of the other device in the conversation.
    pub fn peer(&self, conversation: &ConversationId) -> Result<Identity> {
        let group = self.group(conversation)?;
        group
            .members()
            .find(|member| member.index != group.own_leaf_index())
            .map(|member| Identity(member.signature_key))
            .ok_or(Error::Crypto("find the other member"))
    }

    pub fn encrypt(&self, conversation: &ConversationId, plaintext: &[u8]) -> Result<Vec<u8>> {
        let mut group = self.group(conversation)?;
        let message = group
            .create_message(&self.provider, &self.signer, plaintext)
            .map_err(|_| Error::Crypto("encrypt"))?;
        encode(&message)
    }

    /// Decrypts a message. Accepts application messages only: changes to the
    /// group are [`Error::Rejected`] until multi-device exists.
    pub fn decrypt(&self, conversation: &ConversationId, message: &[u8]) -> Result<Vec<u8>> {
        let mut group = self.group(conversation)?;
        let processed = group
            .process_message(&self.provider, decode_protocol_message(message)?)
            .map_err(|error| match error {
                ProcessMessageError::StorageError(error) => error.into(),
                _ => Error::Rejected,
            })?;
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

    fn group(&self, conversation: &ConversationId) -> Result<MlsGroup> {
        let id = GroupId::from_slice(conversation.as_bytes());
        MlsGroup::load(self.provider.storage(), &id)?.ok_or(Error::UnknownConversation)
    }
}

/// A full disk must not look like a bad welcome, or a good one would be lost.
fn welcome_error(error: WelcomeError<rusqlite::Error>) -> Error {
    match error {
        WelcomeError::StorageError(error)
        | WelcomeError::PublicGroupError(CreationFromExternalError::WriteToStorageError(error)) => {
            error.into()
        }
        _ => Error::Rejected,
    }
}

fn create_config() -> MlsGroupCreateConfig {
    MlsGroupCreateConfig::builder()
        .ciphersuite(CIPHERSUITE)
        // Puts the member list inside the encrypted welcome.
        .use_ratchet_tree_extension(true)
        .build()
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
