//! Encrypted 1:1 conversations with MLS. Groups are in [`groups`].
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
//!
//! # Renewing keys
//!
//! Someone who copies a device's keys must not be able to read the conversation
//! forever. So each side replaces its keys as people take turns writing: a *renewal*
//! (an MLS commit) starts a new *epoch*, with keys that the old ones do not reveal.
//! See ADR 0018.
//!
//! Only one side may renew in each epoch, and the epoch's number says which, so two
//! renewals never compete. A renewal travels with every message until an answer shows
//! that it has arrived, so losing envelopes cannot separate the two sides.

pub mod groups;

use std::fmt;

use openmls::prelude::tls_codec::{Deserialize as _, Serialize as _};
use openmls::prelude::{
    BasicCredential, Capabilities, CapabilitiesPolicy, Ciphersuite, CommitBuilderStageError,
    CreationFromExternalError, CredentialWithKey, ExtensionType, GroupId, KeyPackage, KeyPackageIn,
    LeafNode, LeafNodeIndex, LeafNodeLifetimePolicy, LeafNodeParameters, MlsGroup,
    MlsGroupCreateConfig, MlsGroupJoinConfig, MlsMessageBodyIn, MlsMessageIn, MlsMessageOut,
    OpenMlsProvider, ProcessMessageError, ProcessedMessageContent, ProtocolMessage,
    ProtocolVersion, SelfUpdateError, StagedWelcome, Welcome, WelcomeError,
};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::RustCrypto;
use openmls_sqlite_storage::{Codec, SqliteStorageProvider};
use openmls_traits::crypto::OpenMlsCrypto as _;
use openmls_traits::signatures::Signer as _;
use openmls_traits::storage::StorageProvider as _;
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::store::Transaction;
use crate::{Error, Result};

use groups::Owner;

/// See ADR 0001.
pub const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;

/// Of an Ed25519 signature, in bytes.
pub(crate) const SIGNATURE_LEN: usize = 64;

/// Both devices of a 1:1 conversation. When the two people have more, they go on in a group
/// of [`groups`] (ADR 0039).
const MEMBERS: usize = 2;

/// Devices that renew their keys say so in the capabilities that MLS lets them sign,
/// as if it were an extension. The number is in the range for private use.
const RENEWS_KEYS: ExtensionType = ExtensionType::Unknown(0xF7AC);

/// The other side writes with the previous keys until a renewal reaches it. By the time
/// it can start another epoch, all of those messages have been sent.
const PAST_EPOCHS: usize = 1;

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

impl Identity {
    /// Checks what [`Device::sign`] returned.
    pub(crate) fn check(&self, message: &[u8], signature: &[u8; SIGNATURE_LEN]) -> Result<()> {
        RustCrypto::default()
            .verify_signature(
                CIPHERSUITE.signature_algorithm(),
                message,
                &self.0,
                signature,
            )
            .map_err(|_| Error::Rejected)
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

    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// What an identity consists of. Deliberately without `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Secret {
    pub private: [u8; 32],
    pub public: [u8; 32],
}

/// The device whose keys and conversations are in the database.
pub struct Device<'a> {
    db: &'a Transaction<'a>,
    provider: Provider<'a>,
    signer: SignatureKeyPair,
    /// Set if this is not the first device of its owner.
    owner: Option<Owner>,
}

impl<'a> Device<'a> {
    /// Loads the device, or creates one with a new identity if there is none.
    pub fn open(db: &'a Transaction) -> Result<Self> {
        let provider = Provider {
            crypto: RustCrypto::default(),
            storage: SqliteStorageProvider::new(&db.sql),
        };
        let scheme = CIPHERSUITE.signature_algorithm();
        let sql = "SELECT identity, person, signature FROM device";
        let row = db.sql.query_row(sql, [], |row| {
            let owner: Option<Vec<u8>> = row.get(1)?;
            let owner = owner.map(|person| {
                Ok::<_, rusqlite::Error>(Owner {
                    person: Identity::from_bytes(&person),
                    signature: row.get(2)?,
                })
            });
            Ok((row.get::<_, Vec<u8>>(0)?, owner.transpose()?))
        });
        let (identity, owner) = row.optional()?.unzip();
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
        Ok(Self {
            db,
            provider,
            signer,
            owner: owner.flatten(),
        })
    }

    pub fn identity(&self) -> Identity {
        Identity::from_bytes(self.signer.public())
    }

    /// Whose device this is: the identity of their first one, which is what people compare.
    pub fn person(&self) -> Identity {
        match &self.owner {
            Some(owner) => owner.person.clone(),
            None => self.identity(),
        }
    }

    pub(crate) fn owner(&self) -> Option<&Owner> {
        self.owner.as_ref()
    }

    /// From now on this is another device of `owner`, who has signed for it.
    pub(crate) fn set_owner(&self, owner: &Owner) -> Result<()> {
        owner.check(&self.identity())?;
        let sql = "UPDATE device SET person = ?1, signature = ?2";
        self.db
            .sql
            .execute(sql, params![owner.person.as_bytes(), owner.signature])?;
        Ok(())
    }

    /// To write in a backup, and nowhere else.
    pub(crate) fn secret(&self) -> Result<Secret> {
        // The library gives the private half only as what it stores, which stays the same
        // because existing databases have it.
        #[derive(serde::Deserialize)]
        struct Stored {
            private: Vec<u8>,
            public: Vec<u8>,
        }
        let failed = Error::Crypto("read the identity");
        let stored = Json::to_vec(&self.signer).ok();
        let stored = stored.and_then(|bytes| Json::from_slice::<Stored>(&bytes).ok());
        let halves = stored.and_then(|it| {
            let (private, public) = (it.private.try_into().ok()?, it.public.try_into().ok()?);
            Some(Secret { private, public })
        });
        halves.ok_or(failed)
    }

    /// Takes the identity of a device that is lost, at this time in seconds since 1970. This
    /// one must not have done anything with its own.
    pub(crate) fn become_again(self, secret: &Secret, now: u64) -> Result<()> {
        let scheme = CIPHERSUITE.signature_algorithm();
        let (private, public) = (secret.private.to_vec(), secret.public.to_vec());
        let signer = SignatureKeyPair::from_raw(scheme, private, public);
        let storage = &self.provider.storage;
        SignatureKeyPair::delete(storage, self.signer.public(), scheme)?;
        signer.store(storage)?;
        let sql = "UPDATE device SET identity = ?1, restarted = ?2";
        self.db.sql.execute(sql, params![signer.public(), now])?;
        // Both halves must be of the same key.
        let test = b"tacita recovery test";
        let device = Self { signer, ..self };
        device.identity().check(test, &device.sign(test)?)
    }

    /// When the person began again on this device, in seconds since 1970, or 0.
    pub(crate) fn restarted(&self) -> Result<u64> {
        let sql = "SELECT restarted FROM device";
        Ok(self.db.sql.query_row(sql, [], |row| row.get(0))?)
    }

    /// Signs something outside MLS. The message must start with a text that says what it is
    /// for, which no MLS message does.
    pub(crate) fn sign(&self, message: &[u8]) -> Result<[u8; SIGNATURE_LEN]> {
        let signature = self.signer.sign(message).ok();
        signature
            .and_then(|signature| signature.try_into().ok())
            .ok_or(Error::Crypto("sign"))
    }

    /// Creates a single-use key package, which lets someone start a conversation
    /// with this device while it is offline.
    pub fn key_package(&self) -> Result<Vec<u8>> {
        // The private half stays in the provider's storage.
        let bundle = KeyPackage::builder()
            .leaf_node_capabilities(capabilities())
            .capabilities_policy(CapabilitiesPolicy::Widen)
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

    /// Forgets a conversation and all its keys, if it has any here.
    pub fn delete_conversation(&self, conversation: &ConversationId) -> Result<()> {
        self.forget_renewal(conversation)?;
        match self.group(conversation) {
            Ok(mut group) => Ok(group.delete(self.provider.storage())?),
            Err(Error::UnknownConversation) => Ok(()),
            Err(error) => Err(error),
        }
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
            &MlsGroupJoinConfig::builder()
                .max_past_epochs(PAST_EPOCHS)
                .build(),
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
        let (_, leaf) = peer_leaf(&group)?;
        Ok(Identity::from_bytes(leaf.signature_key().as_slice()))
    }

    /// Encrypts a message, after renewing this device's keys if it is its turn.
    pub fn encrypt(&self, conversation: &ConversationId, plaintext: &[u8]) -> Result<Vec<u8>> {
        let mut group = self.group(conversation)?;
        if both_renew(&group)? && is_turn_of(&group, group.own_leaf_index()) {
            self.renew(conversation, &mut group)?;
        }
        let message = group
            .create_message(&self.provider, &self.signer, plaintext)
            .map_err(|_| Error::Crypto("encrypt"))?;
        let mut bytes = self.unconfirmed_renewal(conversation)?.unwrap_or_default();
        bytes.extend(encode(&message)?);
        Ok(bytes)
    }

    /// Decrypts a message, after applying the renewal that may come with it. Any other
    /// change to the group is [`Error::Rejected`].
    ///
    /// After an error the caller must undo its transaction, or a renewal could remain
    /// applied without its message.
    pub fn decrypt(&self, conversation: &ConversationId, message: &[u8]) -> Result<Vec<u8>> {
        let mut group = self.group(conversation)?;
        let (renewal, message) = decode_message(message)?;
        // Usually it is a repetition of one already applied.
        if let Some(renewal) = renewal
            && renewal.epoch() == group.epoch()
        {
            self.apply_renewal(&mut group, renewal)?;
        }
        let current = message.epoch() == group.epoch();
        let ProcessedMessageContent::ApplicationMessage(message) =
            self.process(&mut group, message)?
        else {
            // Nothing has been applied yet, so dropping it leaves the group as it was.
            return Err(Error::Rejected);
        };
        if current {
            // Only who has this device's latest renewal can write with these keys.
            self.forget_renewal(conversation)?;
        }
        Ok(message.into_bytes())
    }

    /// Replaces this device's keys and starts a new epoch.
    fn renew(&self, conversation: &ConversationId, group: &mut MlsGroup) -> Result<()> {
        let renewal = group
            .self_update(&self.provider, &self.signer, LeafNodeParameters::default())
            .map_err(renewal_error)?;
        // At once, without asking anyone: in this epoch nobody else can.
        group
            .merge_pending_commit(&self.provider)
            .map_err(|_| Error::Crypto("apply renewal"))?;
        let sql = "INSERT OR REPLACE INTO renewals (conversation, renewal) VALUES (?1, ?2)";
        let renewal = encode(&renewal.into_commit())?;
        let values = params![conversation.as_bytes(), renewal];
        self.db.sql.execute(sql, values)?;
        Ok(())
    }

    fn unconfirmed_renewal(&self, conversation: &ConversationId) -> Result<Option<Vec<u8>>> {
        let sql = "SELECT renewal FROM renewals WHERE conversation = ?1";
        let row = |row: &Row| row.get(0);
        let renewal = self.db.sql.query_row(sql, [conversation.as_bytes()], row);
        Ok(renewal.optional()?)
    }

    fn forget_renewal(&self, conversation: &ConversationId) -> Result<()> {
        let sql = "DELETE FROM renewals WHERE conversation = ?1";
        self.db.sql.execute(sql, [conversation.as_bytes()])?;
        Ok(())
    }

    /// Accepts new keys from the other side, and nothing else: the commit could also
    /// add a member or replace the identity that people have compared.
    fn apply_renewal(&self, group: &mut MlsGroup, renewal: ProtocolMessage) -> Result<()> {
        let (index, before) = peer_leaf(group)?;
        let before = before.clone();
        if !is_turn_of(group, index) {
            return Err(Error::Rejected);
        }
        let ProcessedMessageContent::StagedCommitMessage(commit) = self.process(group, renewal)?
        else {
            return Err(Error::Rejected);
        };
        let same_person = commit.update_path_leaf_node().is_some_and(|after| {
            after.signature_key() == before.signature_key()
                && after.credential() == before.credential()
        });
        if !same_person || commit.queued_proposals().next().is_some() {
            return Err(Error::Rejected);
        }
        group
            .merge_staged_commit(&self.provider, *commit)
            .map_err(|_| Error::Crypto("apply renewal"))
    }

    fn process(
        &self,
        group: &mut MlsGroup,
        message: ProtocolMessage,
    ) -> Result<ProcessedMessageContent> {
        let processed = group.process_message(&self.provider, message);
        let processed = processed.map_err(|error| match error {
            ProcessMessageError::StorageError(error) => error.into(),
            _ => Error::Rejected,
        })?;
        Ok(processed.into_content())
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

fn peer_leaf(group: &MlsGroup) -> Result<(LeafNodeIndex, &LeafNode)> {
    group
        .members()
        .find(|member| member.index != group.own_leaf_index())
        .and_then(|member| Some((member.index, group.public_group().leaf(member.index)?)))
        .ok_or(Error::Crypto("find the other member"))
}

/// Not in conversations that started before renewals existed.
fn both_renew(group: &MlsGroup) -> Result<bool> {
    let renews = |leaf: &LeafNode| leaf.capabilities().extensions().contains(&RENEWS_KEYS);
    let (_, peer) = peer_leaf(group)?;
    Ok(group.own_leaf_node().is_some_and(renews) && renews(peer))
}

/// Whether this member is the one that may renew its keys now. The two take turns,
/// starting with the one who was invited to the group: its first keys are the oldest.
fn is_turn_of(group: &MlsGroup, member: LeafNodeIndex) -> bool {
    group.epoch().as_u64() % MEMBERS as u64 == u64::from(member.u32())
}

/// What this device can do. What MLS requires is added by the library.
fn capabilities() -> Capabilities {
    Capabilities::builder()
        .extensions(vec![RENEWS_KEYS])
        .build()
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

/// So that a full disk is called by its name.
fn renewal_error(error: SelfUpdateError<rusqlite::Error>) -> Error {
    match error {
        SelfUpdateError::StorageError(error)
        | SelfUpdateError::CommitBuilderStageError(CommitBuilderStageError::KeyStoreError(error)) => {
            error.into()
        }
        _ => Error::Crypto("renew keys"),
    }
}

fn create_config() -> MlsGroupCreateConfig {
    MlsGroupCreateConfig::builder()
        .ciphersuite(CIPHERSUITE)
        // Puts the member list inside the encrypted welcome.
        .use_ratchet_tree_extension(true)
        .max_past_epochs(PAST_EPOCHS)
        .capabilities(capabilities())
        .capabilities_policy(CapabilitiesPolicy::Widen)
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

/// Reads a message and the renewal that may come before it.
fn decode_message(mut bytes: &[u8]) -> Result<(Option<ProtocolMessage>, ProtocolMessage)> {
    let first = MlsMessageIn::tls_deserialize(&mut bytes).map_err(|_| Error::Malformed)?;
    let second = match bytes {
        [] => None,
        rest => Some(decode(rest)?),
    };
    let protocol = |message: MlsMessageIn| {
        let message = message.try_into_protocol_message();
        message.map_err(|_| Error::Malformed)
    };
    Ok(match second {
        None => (None, protocol(first)?),
        Some(second) => (Some(protocol(first)?), protocol(second)?),
    })
}
