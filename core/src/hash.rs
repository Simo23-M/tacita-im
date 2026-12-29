use openmls::prelude::OpenMlsCrypto as _;
use openmls_rust_crypto::RustCrypto;
use openmls_traits::types::HashType;

use crate::{Error, Result};

pub(crate) fn sha256(data: &[u8]) -> Result<[u8; 32]> {
    let hash = RustCrypto::default().hash(HashType::Sha2_256, data).ok();
    let hash = hash.and_then(|hash| hash.try_into().ok());
    hash.ok_or(Error::Crypto("hash"))
}
