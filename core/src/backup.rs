//! A copy of the chats in a file that only its key opens. See ADR 0045.
//!
//! The file begins with [`MAGIC`] and a random salt. From this and the [`BackupKey`] comes the
//! key for the rest, which is cut into chunks: each is encrypted with its position, and the
//! last one says so. Nobody can change, move or take away anything without being noticed.
//!
//! Inside there are records: a byte for the kind, four for the length, then the data. What
//! each contains is in `client/backup.rs`.

use std::fmt;
use std::io::{Read, Write};
use std::str::FromStr;

use openmls::prelude::OpenMlsCrypto as _;
use openmls_rust_crypto::RustCrypto;
use openmls_traits::types::{AeadType, HashType};

use crate::random::random_bytes;
use crate::recovery::RecoveryKey;
use crate::{Error, Result};

/// The last byte is the version of the format.
const MAGIC: &[u8; 15] = b"tacita backup\x00\x01";
const LABEL: &[u8] = b"tacita backup v1";
const SALT_LEN: usize = 16;

/// How much there is in each chunk but the last, which has less.
const CHUNK: usize = 64 * 1024;
/// What encrypting adds to each.
const TAG: usize = 16;

/// Longest record, in bytes: whoever reads one must keep it in memory.
const MAX_RECORD: usize = 4 * 1024 * 1024;

/// Opens one file. It is written as a [`RecoveryKey`], but is good for nothing else.
/// Deliberately without `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct BackupKey(RecoveryKey);

impl BackupKey {
    pub(crate) fn new() -> Result<Self> {
        RecoveryKey::new().map(Self)
    }

    fn derive(&self, salt: &[u8; SALT_LEN]) -> Result<[u8; 32]> {
        let failed = |_| Error::Crypto("derive the key of a copy");
        let crypto = RustCrypto::default();
        let secret = crypto
            .hkdf_extract(HashType::Sha2_256, salt, self.0.secret())
            .map_err(failed)?;
        let key = crypto
            .hkdf_expand(HashType::Sha2_256, secret.as_slice(), LABEL, 32)
            .map_err(failed)?;
        Ok(key.as_slice().try_into().expect("the length asked for"))
    }
}

impl fmt::Display for BackupKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for BackupKey {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        text.parse().map(Self)
    }
}

/// Never repeats with the same key, which is of one file.
fn nonce(position: u64, last: bool) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce[..8].copy_from_slice(&position.to_be_bytes());
    nonce[11] = u8::from(last);
    nonce
}

/// Writes the records of a copy.
pub(crate) struct Sealer<W> {
    out: W,
    key: [u8; 32],
    position: u64,
    pending: Vec<u8>,
}

impl<W: Write> Sealer<W> {
    pub fn new(mut out: W, key: &BackupKey) -> Result<Self> {
        let salt = random_bytes()?;
        out.write_all(MAGIC)?;
        out.write_all(&salt)?;
        Ok(Self {
            out,
            key: key.derive(&salt)?,
            position: 0,
            pending: Vec::with_capacity(CHUNK),
        })
    }

    pub fn record(&mut self, kind: u8, data: &[u8]) -> Result<()> {
        if data.len() > MAX_RECORD {
            return Err(Error::TooLong);
        }
        let length = u32::try_from(data.len()).expect("less than the limit");
        self.write(&[kind])?;
        self.write(&length.to_be_bytes())?;
        self.write(data)
    }

    /// Without this the file is not whole, and does not open.
    pub fn finish(mut self) -> Result<W> {
        self.seal(true)?;
        self.out.flush()?;
        Ok(self.out)
    }

    fn write(&mut self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            let (now, later) = data.split_at(data.len().min(CHUNK - self.pending.len()));
            self.pending.extend(now);
            data = later;
            if self.pending.len() == CHUNK {
                self.seal(false)?;
            }
        }
        Ok(())
    }

    fn seal(&mut self, last: bool) -> Result<()> {
        let nonce = nonce(self.position, last);
        let kind = AeadType::ChaCha20Poly1305;
        let sealed = RustCrypto::default()
            .aead_encrypt(kind, &self.key, &self.pending, &nonce, &[])
            .map_err(|_| Error::Crypto("encrypt a copy"))?;
        self.out.write_all(&sealed)?;
        self.position += 1;
        self.pending.clear();
        Ok(())
    }
}

/// Reads them again.
pub(crate) struct Opener<R> {
    from: R,
    key: [u8; 32],
    position: u64,
    /// What has been opened and not yet read, from `used` on.
    open: Vec<u8>,
    used: usize,
    last: bool,
}

impl<R: Read> Opener<R> {
    /// Fails with [`Error::WrongBackupKey`] if the key is of another file.
    pub fn new(mut from: R, key: &BackupKey) -> Result<Self> {
        let mut magic = [0; MAGIC.len()];
        let mut salt = [0; SALT_LEN];
        if fill(&mut from, &mut magic)? < magic.len() || magic[..14] != MAGIC[..14] {
            return Err(Error::WrongBackupKey);
        }
        if magic != *MAGIC {
            return Err(Error::Unsupported);
        }
        if fill(&mut from, &mut salt)? < SALT_LEN {
            return Err(Error::DamagedBackup);
        }
        let mut opener = Self {
            from,
            key: key.derive(&salt)?,
            position: 0,
            open: Vec::new(),
            used: 0,
            last: false,
        };
        match opener.more() {
            Err(Error::DamagedBackup) => Err(Error::WrongBackupKey),
            result => result.map(|()| opener),
        }
    }

    /// The next one, or `None` after the last.
    pub fn record(&mut self) -> Result<Option<(u8, Vec<u8>)>> {
        while self.used == self.open.len() {
            if self.last {
                return Ok(None);
            }
            self.more()?;
        }
        let kind = self.read::<1>()?[0];
        let length = u32::from_be_bytes(self.read()?) as usize;
        if length > MAX_RECORD {
            return Err(Error::DamagedBackup);
        }
        let mut data = vec![0; length];
        self.read_into(&mut data)?;
        Ok(Some((kind, data)))
    }

    fn read<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut data = [0; N];
        self.read_into(&mut data)?;
        Ok(data)
    }

    fn read_into(&mut self, mut data: &mut [u8]) -> Result<()> {
        while !data.is_empty() {
            let ready = &self.open[self.used..];
            if ready.is_empty() {
                if self.last {
                    return Err(Error::DamagedBackup);
                }
                self.more()?;
                continue;
            }
            let count = ready.len().min(data.len());
            data[..count].copy_from_slice(&ready[..count]);
            self.used += count;
            data = &mut data[count..];
        }
        Ok(())
    }

    /// Opens the next chunk. Only the last is shorter than the others.
    fn more(&mut self) -> Result<()> {
        let mut sealed = vec![0; CHUNK + TAG];
        let length = fill(&mut self.from, &mut sealed)?;
        self.last = length < sealed.len();
        let nonce = nonce(self.position, self.last);
        let kind = AeadType::ChaCha20Poly1305;
        self.open = RustCrypto::default()
            .aead_decrypt(kind, &self.key, &sealed[..length], &nonce, &[])
            .map_err(|_| Error::DamagedBackup)?;
        self.used = 0;
        self.position += 1;
        Ok(())
    }
}

/// Reads until the end of `into` or of the file. Returns how much there was.
fn fill(from: &mut impl Read, into: &mut [u8]) -> Result<usize> {
    let mut done = 0;
    while done < into.len() {
        match from.read(&mut into[done..]) {
            Ok(0) => break,
            Ok(count) => done += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(key: &BackupKey, records: &[Vec<u8>]) -> Vec<u8> {
        let mut sealer = Sealer::new(Vec::new(), key).unwrap();
        for (kind, record) in (0..).zip(records) {
            sealer.record(kind, record).unwrap();
        }
        sealer.finish().unwrap()
    }

    fn read(key: &BackupKey, file: &[u8]) -> Result<Vec<Vec<u8>>> {
        let mut opener = Opener::new(file, key)?;
        let mut records = Vec::new();
        while let Some((kind, record)) = opener.record()? {
            assert_eq!(usize::from(kind), records.len());
            records.push(record);
        }
        Ok(records)
    }

    #[test]
    fn records_of_every_length_come_back() {
        let key = BackupKey::new().unwrap();
        // The third fills a chunk exactly, with the five bytes before each.
        let first = CHUNK - 3 * 5 - 1;
        for records in [
            vec![],
            vec![vec![]],
            vec![vec![1], vec![], vec![2; first], vec![3; 3 * CHUNK], vec![4]],
            vec![vec![1], vec![], vec![2; first]],
        ] {
            let file = write(&key, &records);
            assert_eq!(read(&key, &file), Ok(records));
        }
    }

    #[test]
    fn nothing_can_be_changed_or_taken_away() {
        let key: BackupKey = BackupKey::new().unwrap().to_string().parse().unwrap();
        let file = write(&key, &[vec![1; 3 * CHUNK]]);
        let other = BackupKey::new().unwrap();
        assert_eq!(read(&other, &file), Err(Error::WrongBackupKey));
        assert_eq!(
            read(&key, b"something else, and long enough"),
            Err(Error::WrongBackupKey)
        );

        let begin = MAGIC.len() + SALT_LEN;
        let sealed = CHUNK + TAG;
        // Cut in the middle of a chunk, and after a whole one.
        for length in [file.len() - 1, begin + 2 * sealed, begin + 2 * sealed + 9] {
            assert_eq!(read(&key, &file[..length]), Err(Error::DamagedBackup));
        }
        let mut swapped = file.clone();
        swapped[begin + sealed..begin + 3 * sealed].rotate_left(sealed);
        assert_eq!(read(&key, &swapped), Err(Error::DamagedBackup));
        let mut later = file;
        later[MAGIC.len() - 1] = 2;
        assert_eq!(read(&key, &later), Err(Error::Unsupported));
    }
}
