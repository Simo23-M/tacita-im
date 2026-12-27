//! The stickers that this device's owner has kept. They never leave the device by
//! themselves: sending one is sending a file.

use openmls::prelude::OpenMlsCrypto as _;
use openmls_rust_crypto::RustCrypto;
use openmls_traits::types::HashType;
use rusqlite::{OptionalExtension as _, params};

use super::Client;
use crate::media::Format;
use crate::{Error, Result};

/// Largest sticker, in bytes.
pub const MAX_STICKER: usize = 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct Sticker {
    pub id: i64,
    pub format: Format,
    pub width: u16,
    pub height: u16,
}

impl Client {
    /// The stickers kept, the last used first.
    pub fn stickers(&mut self) -> Result<Vec<Sticker>> {
        self.store.transaction(|db| {
            let sql = "SELECT id, format, width, height FROM stickers ORDER BY used DESC";
            let mut statement = db.sql.prepare(sql)?;
            let rows = statement.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
            rows.map(|row| {
                let (id, format, width, height) = row?;
                Ok(Sticker {
                    id,
                    format: Format::from_number(format).ok_or(Error::Damaged)?,
                    width,
                    height,
                })
            })
            .collect()
        })
    }

    /// Keeps a sticker. One that is already here becomes the last used.
    pub fn keep_sticker(
        &mut self,
        format: Format,
        width: u16,
        height: u16,
        data: &[u8],
    ) -> Result<()> {
        if data.is_empty() || data.len() > MAX_STICKER {
            return Err(Error::TooLong);
        }
        let hash = RustCrypto::default()
            .hash(HashType::Sha2_256, data)
            .map_err(|_| Error::Crypto("hash a sticker"))?;
        self.store.transaction(|db| {
            let sql = "INSERT INTO stickers (hash, format, width, height, data, used)
                       VALUES (?1, ?2, ?3, ?4, ?5,
                               (SELECT coalesce(max(used), 0) + 1 FROM stickers))
                       ON CONFLICT (hash) DO UPDATE SET used = excluded.used";
            let params = params![hash, format.number(), width, height, data];
            db.sql.execute(sql, params)?;
            Ok(())
        })
    }

    pub fn sticker(&mut self, id: i64) -> Result<Vec<u8>> {
        self.store.transaction(|db| {
            let sql = "SELECT data FROM stickers WHERE id = ?1";
            let data = db.sql.query_row(sql, [id], |row| row.get(0)).optional()?;
            data.ok_or(Error::NoFile)
        })
    }

    pub fn forget_sticker(&mut self, id: i64) -> Result<()> {
        self.store.transaction(|db| {
            db.sql.execute("DELETE FROM stickers WHERE id = ?1", [id])?;
            Ok(())
        })
    }
}
