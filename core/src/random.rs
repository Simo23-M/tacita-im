use crate::{Error, Result};

/// 128 unpredictable bits from the operating system: enough that ids never
/// collide and cannot be guessed.
pub(crate) fn random_id() -> Result<[u8; 16]> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| Error::Crypto("read system randomness"))?;
    Ok(bytes)
}
