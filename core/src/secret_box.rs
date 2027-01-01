//! What a relay keeps under a number, and can neither read nor connect to what the number
//! comes from. For [`nickname`](crate::nickname) and [`recovery`](crate::recovery).

use openmls::prelude::OpenMlsCrypto as _;
use openmls_rust_crypto::RustCrypto;
use openmls_traits::types::{AeadType, HashType};

use crate::address::RelayAddress;
use crate::nickname::NameId;
use crate::random::random_bytes;
use crate::{Error, Result};

const ID_LEN: usize = 16;
const NONCE_LEN: usize = 12;

pub(crate) type SealKey = [u8; 32];

/// They differ from relay to relay, so that two relays cannot compare what they have.
pub(crate) fn derive(
    relay: &RelayAddress,
    secret: &[u8],
    label: &[u8],
) -> Result<(NameId, SealKey)> {
    let failed = |_| Error::Crypto("derive a place on the relay");
    let crypto = RustCrypto::default();
    let relay = relay.to_string();
    let secret = crypto
        .hkdf_extract(HashType::Sha2_256, relay.as_bytes(), secret)
        .map_err(failed)?;
    let length = ID_LEN + size_of::<SealKey>();
    let bytes = crypto
        .hkdf_expand(HashType::Sha2_256, secret.as_slice(), label, length)
        .map_err(failed)?;
    let (id, key) = bytes.as_slice().split_at(ID_LEN);
    Ok((
        NameId::from_bytes(id.try_into().expect("the length asked for")),
        key.try_into().expect("the length asked for"),
    ))
}

/// `version` goes first, so that the format can change.
pub(crate) fn seal(key: &SealKey, version: u8, plain: &[u8]) -> Result<Vec<u8>> {
    let nonce: [u8; NONCE_LEN] = random_bytes()?;
    let sealed = RustCrypto::default()
        .aead_encrypt(AeadType::ChaCha20Poly1305, key, plain, &nonce, &[version])
        .map_err(|_| Error::Crypto("seal for the relay"))?;
    Ok([&[version], &nonce[..], &sealed].concat())
}

pub(crate) fn open(key: &SealKey, version: u8, bytes: &[u8]) -> Result<Vec<u8>> {
    let (&found, rest) = bytes.split_first().ok_or(Error::Malformed)?;
    if found != version {
        return Err(Error::Unsupported);
    }
    let (nonce, sealed) = rest
        .split_first_chunk::<NONCE_LEN>()
        .ok_or(Error::Malformed)?;
    RustCrypto::default()
        .aead_decrypt(AeadType::ChaCha20Poly1305, key, sealed, nonce, &[version])
        .map_err(|_| Error::Rejected)
}
