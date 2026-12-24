//! Step 3: encrypted 1:1 conversations with MLS.
//!
//! A device is one MLS member (see `docs/architecture.md`). All data goes in and
//! out as bytes, because it comes from and goes to an untrusted network.

#![allow(dead_code, unused_variables)] // Remove once this step is implemented.

use std::collections::HashMap;
use std::fmt;

use openmls::prelude::{Ciphersuite, MlsGroup};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;

use crate::Result;

/// See ADR 0001.
pub const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;

/// Plaintexts are padded to a multiple of this, to hide their exact length.
/// OpenMLS does it through `padding_size` in the group configuration.
pub const PADDING: usize = 256;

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

pub struct Device {
    provider: OpenMlsRustCrypto,
    signer: SignatureKeyPair,
    conversations: HashMap<ConversationId, MlsGroup>,
}

impl Device {
    /// Creates a device with a new identity.
    pub fn new() -> Result<Self> {
        todo!("step 3")
    }

    pub fn identity(&self) -> Identity {
        todo!("step 3")
    }

    /// Creates a single-use key package, which lets someone start a conversation
    /// with this device while it is offline.
    pub fn key_package(&mut self) -> Result<Vec<u8>> {
        todo!("step 3")
    }

    /// Starts a conversation and returns the welcome message for the other side.
    ///
    /// The key package arrives through a server that may be hostile, so it must
    /// be validated *and* belong to `expected`, the identity read from the QR
    /// code. Otherwise the server could substitute its own.
    pub fn start_conversation(
        &mut self,
        expected: &Identity,
        key_package: &[u8],
    ) -> Result<(ConversationId, Vec<u8>)> {
        todo!("step 3")
    }

    /// Joins the conversation described by a welcome message.
    pub fn join(&mut self, welcome: &[u8]) -> Result<ConversationId> {
        todo!("step 3")
    }

    /// The identity of the other device in the conversation.
    pub fn peer(&self, conversation: &ConversationId) -> Result<Identity> {
        todo!("step 3")
    }

    pub fn encrypt(&mut self, conversation: &ConversationId, plaintext: &[u8]) -> Result<Vec<u8>> {
        todo!("step 3")
    }

    /// Decrypts a message. Accepts application messages only: changes to the
    /// group are [`Error::Rejected`](crate::Error::Rejected) until multi-device exists.
    pub fn decrypt(&mut self, conversation: &ConversationId, message: &[u8]) -> Result<Vec<u8>> {
        todo!("step 3")
    }
}
