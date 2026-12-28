//! How the two ends reach the same keys, and what they do with them.

use chacha20poly1305::aead::Aead as _;
use chacha20poly1305::{ChaCha20Poly1305, KeyInit as _};
use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::{Code, Error};

/// A random number that is used once.
pub type Nonce = [u8; 16];

pub fn random<const N: usize>() -> Result<Zeroizing<[u8; N]>, Error> {
    let mut bytes = Zeroizing::new([0; N]);
    getrandom::fill(bytes.as_mut_slice()).map_err(|_| Error::NoRandomness)?;
    Ok(bytes)
}

/// What only the two ends know: whoever has read the code but has neither private key cannot
/// find it, and neither can whoever stands between them without the code.
pub fn root(
    private: &StaticSecret,
    other: &[u8; 32],
    code: &Code,
    phone: &[u8; 32],
) -> Result<Zeroizing<[u8; 32]>, Error> {
    let shared = private.diffie_hellman(&PublicKey::from(*other));
    if !shared.was_contributory() {
        return Err(Error::Broken);
    }
    let info = [b"tacita browser v1", &code.relay[..], &code.public, phone].concat();
    let secret = Hkdf::<Sha256>::new(Some(code.secret.as_slice()), shared.as_bytes());
    let mut root = Zeroizing::new([0; 32]);
    let done = secret.expand(&info, root.as_mut_slice());
    done.map(|()| root).map_err(|_| Error::Broken)
}

struct Direction {
    cipher: ChaCha20Poly1305,
    /// Never sent: packets arrive all and in order, or the keys change.
    next: u64,
}

impl Direction {
    fn count(&mut self) -> Result<[u8; 12], Error> {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.next.to_be_bytes());
        self.next = self.next.checked_add(1).ok_or(Error::Broken)?;
        Ok(nonce)
    }
}

/// One key for each direction, for as long as both are in the room.
pub struct Keys {
    leaving: Direction,
    arriving: Direction,
}

impl Keys {
    pub fn new(
        root: &[u8; 32],
        phone: &Nonce,
        browser: &Nonce,
        is_phone: bool,
    ) -> Result<Self, Error> {
        let expand = Hkdf::<Sha256>::new(None, root);
        let direction = |from_phone: bool| {
            let info = [&b"packets"[..], phone, browser, &[u8::from(from_phone)]].concat();
            let mut key = Zeroizing::new([0; 32]);
            let done = expand.expand(&info, key.as_mut_slice());
            done.map_err(|_| Error::Broken)?;
            Ok(Direction {
                cipher: ChaCha20Poly1305::new((&*key).into()),
                next: 0,
            })
        };
        Ok(Self {
            leaving: direction(is_phone)?,
            arriving: direction(!is_phone)?,
        })
    }

    pub fn seal(&mut self, piece: &[u8]) -> Result<Vec<u8>, Error> {
        let nonce = self.leaving.count()?;
        let sealed = self.leaving.cipher.encrypt(&nonce.into(), piece);
        sealed.map_err(|_| Error::Broken)
    }

    pub fn open(&mut self, piece: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
        let nonce = self.arriving.count()?;
        let opened = self.arriving.cipher.decrypt(&nonce.into(), piece);
        opened.map(Zeroizing::new).map_err(|_| Error::Broken)
    }
}
