//! Throwaway check that OpenMLS runs behind the bridge. Not the Tacita core:
//! both clients live in memory and nothing is persisted.

use std::fmt::Display;

use openmls::prelude::{tls_codec::*, *};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;

const SUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;

pub struct RoundTrip {
    pub decrypted: String,
    pub ciphertext_len: u32,
}

// `setup_default_user_utils()` is deliberately not called: it prints OpenMLS
// trace logs to the console, even in release builds.

/// Alice invites Bob, encrypts `text`, and Bob decrypts it.
pub fn mls_round_trip(text: String) -> Result<RoundTrip, String> {
    let (alice, mut alice_group, bob, mut bob_group) = connected_pair()?;
    let wire = encrypt(&alice, &mut alice_group, text.as_bytes())?;
    let decrypted = decrypt(&bob, &mut bob_group, &wire)?;
    Ok(RoundTrip {
        decrypted: String::from_utf8(decrypted).map_err(err("utf-8"))?,
        ciphertext_len: wire.len() as u32,
    })
}

struct Client {
    provider: OpenMlsRustCrypto,
    signer: SignatureKeyPair,
    credential: CredentialWithKey,
}

impl Client {
    fn new(name: &str) -> Result<Self, String> {
        let signer = SignatureKeyPair::new(SUITE.signature_algorithm()).map_err(err("keys"))?;
        let credential = CredentialWithKey {
            credential: BasicCredential::new(name.into()).into(),
            signature_key: signer.public().into(),
        };
        Ok(Self {
            provider: OpenMlsRustCrypto::default(),
            signer,
            credential,
        })
    }
}

fn connected_pair() -> Result<(Client, MlsGroup, Client, MlsGroup), String> {
    let alice = Client::new("alice")?;
    let bob = Client::new("bob")?;

    let bob_key_package = KeyPackage::builder()
        .build(SUITE, &bob.provider, &bob.signer, bob.credential.clone())
        .map_err(err("key package"))?;

    let config = MlsGroupCreateConfig::builder()
        .ciphersuite(SUITE)
        .use_ratchet_tree_extension(true)
        .build();
    let mut alice_group = MlsGroup::new(
        &alice.provider,
        &alice.signer,
        &config,
        alice.credential.clone(),
    )
    .map_err(err("create group"))?;

    let (_commit, welcome, _info) = alice_group
        .add_members(
            &alice.provider,
            &alice.signer,
            std::slice::from_ref(bob_key_package.key_package()),
        )
        .map_err(err("add member"))?;
    alice_group
        .merge_pending_commit(&alice.provider)
        .map_err(err("merge commit"))?;

    // Go through bytes, as a real network would.
    let wire = welcome.tls_serialize_detached().map_err(err("encode"))?;
    let message = MlsMessageIn::tls_deserialize_exact(&wire).map_err(err("decode"))?;
    let MlsMessageBodyIn::Welcome(welcome) = message.extract() else {
        return Err("expected a welcome message".into());
    };
    let bob_group = StagedWelcome::new_from_welcome(
        &bob.provider,
        &MlsGroupJoinConfig::default(),
        welcome,
        None,
    )
    .map_err(err("read welcome"))?
    .into_group(&bob.provider)
    .map_err(err("join group"))?;

    Ok((alice, alice_group, bob, bob_group))
}

fn encrypt(from: &Client, group: &mut MlsGroup, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    group
        .create_message(&from.provider, &from.signer, plaintext)
        .map_err(err("encrypt"))?
        .tls_serialize_detached()
        .map_err(err("encode"))
}

fn decrypt(to: &Client, group: &mut MlsGroup, wire: &[u8]) -> Result<Vec<u8>, String> {
    let message = MlsMessageIn::tls_deserialize_exact(wire)
        .map_err(err("decode"))?
        .try_into_protocol_message()
        .map_err(err("unexpected message"))?;
    let processed = group
        .process_message(&to.provider, message)
        .map_err(err("decrypt"))?;
    match processed.into_content() {
        ProcessedMessageContent::ApplicationMessage(m) => Ok(m.into_bytes()),
        _ => Err("expected an application message".into()),
    }
}

fn err<E: Display>(step: &'static str) -> impl Fn(E) -> String {
    move |e| format!("{step}: {e}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_preserves_text() {
        let result = mls_round_trip("ciao, è segreto 🤫".into()).unwrap();
        assert_eq!(result.decrypted, "ciao, è segreto 🤫");
    }

    #[test]
    fn plaintext_is_not_on_the_wire() {
        let (alice, mut group, ..) = connected_pair().unwrap();
        let wire = encrypt(&alice, &mut group, b"plaintext-marker").unwrap();
        assert!(!wire.windows(16).any(|w| w == b"plaintext-marker"));
    }

    #[test]
    fn altered_message_is_rejected() {
        let (alice, mut alice_group, bob, mut bob_group) = connected_pair().unwrap();
        let mut wire = encrypt(&alice, &mut alice_group, b"hello").unwrap();
        *wire.last_mut().unwrap() ^= 1;
        assert!(decrypt(&bob, &mut bob_group, &wire).is_err());
    }

    #[test]
    fn replayed_message_is_rejected() {
        let (alice, mut alice_group, bob, mut bob_group) = connected_pair().unwrap();
        let wire = encrypt(&alice, &mut alice_group, b"hello").unwrap();
        decrypt(&bob, &mut bob_group, &wire).unwrap();
        assert!(decrypt(&bob, &mut bob_group, &wire).is_err());
    }
}
