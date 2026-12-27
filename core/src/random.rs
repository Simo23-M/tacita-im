use crate::{Error, Result};

/// Unpredictable bytes from the operating system.
pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| Error::Crypto("read system randomness"))?;
    Ok(bytes)
}
