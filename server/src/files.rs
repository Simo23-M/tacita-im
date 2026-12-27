//! Parts of photos, recordings and other files, too large for envelopes. See ADR 0024.
//!
//! They have a database of their own, so that they cannot take the room of messages nor
//! make them wait for the disk.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension as _, params};

use crate::store::{Error, Id, Result, create_file, hash, prepare};

/// A part is deleted after this many days, like the envelope that tells of it.
pub const FILE_DAYS: u32 = crate::store::ENVELOPE_DAYS;

/// Each entry upgrades the database by one version. Only ever add to the end.
const MIGRATIONS: &[&str] = &[include_str!("schema_files.sql")];

pub struct Files {
    connection: Connection,
    /// The last day on which expired parts were deleted.
    cleaned: Option<u32>,
}

impl Files {
    /// Opens the database, creating it if missing, and keeps it within `max_bytes`.
    pub fn open(
        path: &Path,
        max_bytes: u64,
    ) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        create_file(path)?;
        Ok(Self {
            connection: prepare(Connection::open(path)?, MIGRATIONS, max_bytes)?,
            cleaned: None,
        })
    }

    /// Forgets everything when dropped, for tests.
    pub fn in_memory() -> Self {
        let connection = Connection::open_in_memory().expect("memory is available");
        Self {
            connection: prepare(connection, MIGRATIONS, 1 << 30).expect("the schema is valid"),
            cleaned: None,
        }
    }

    /// Stores a part and returns `true`, or `false` if it is already here. Its id is a
    /// secret of those who use it, so it can only be the same one again. Asks `allowed` only
    /// if it has to add something.
    pub fn add(
        &mut self,
        id: &Id,
        erase_key: &Id,
        payload: &[u8],
        today: u32,
        allowed: impl FnOnce() -> bool,
    ) -> Result<bool> {
        self.clean(today)?;
        let sql = "SELECT EXISTS (SELECT 1 FROM parts WHERE id = ?1)";
        let mut statement = self.connection.prepare_cached(sql)?;
        if statement.query_row([id], |row| row.get(0))? {
            return Ok(false);
        }
        if !allowed() {
            return Err(Error::NotAllowed);
        }
        let sql = "INSERT INTO parts (id, erase_key, arrived, payload) VALUES (?1, ?2, ?3, ?4)";
        self.connection.prepare_cached(sql)?.execute(params![
            id,
            hash(erase_key),
            today,
            payload
        ])?;
        Ok(true)
    }

    pub fn read(&mut self, id: &Id, today: u32) -> Result<Vec<u8>> {
        self.clean(today)?;
        let sql = "SELECT payload FROM parts WHERE id = ?1";
        let mut statement = self.connection.prepare_cached(sql)?;
        let payload = statement.query_row([id], |row| row.get(0)).optional()?;
        payload.ok_or(Error::NotFound)
    }

    /// Deletes a part before it expires.
    pub fn erase(&mut self, id: &Id, erase_key: &Id) -> Result<()> {
        // The key is compared as a hash, so the time it takes says nothing useful.
        let sql = "DELETE FROM parts WHERE id = ?1 AND erase_key = ?2";
        let mut statement = self.connection.prepare_cached(sql)?;
        match statement.execute(params![id, hash(erase_key)])? {
            0 => Err(Error::NotFound),
            _ => Ok(()),
        }
    }

    /// Deletes what has expired, once a day.
    fn clean(&mut self, today: u32) -> Result<()> {
        if self.cleaned == Some(today) {
            return Ok(());
        }
        self.connection.execute(
            "DELETE FROM parts WHERE arrived < ?1",
            [today.saturating_sub(FILE_DAYS)],
        )?;
        self.connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        self.cleaned = Some(today);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PART: Id = [1; 16];
    const KEY: Id = [2; 16];
    const DAY: u32 = 20_000;

    #[test]
    fn a_part_is_written_once_and_expires() {
        let mut files = Files::in_memory();
        assert_eq!(files.read(&PART, DAY), Err(Error::NotFound));
        let refused = files.add(&PART, &KEY, b"part", DAY, || false);
        assert_eq!(refused, Err(Error::NotAllowed));
        assert_eq!(files.add(&PART, &KEY, b"part", DAY, || true), Ok(true));
        // Repeating it costs nothing and changes nothing.
        assert_eq!(files.add(&PART, &KEY, b"other", DAY, || false), Ok(false));
        assert_eq!(files.read(&PART, DAY + FILE_DAYS), Ok(b"part".to_vec()));
        let expired = files.read(&PART, DAY + FILE_DAYS + 1);
        assert_eq!(expired, Err(Error::NotFound));
    }

    #[test]
    fn only_those_with_the_key_can_erase() {
        let mut files = Files::in_memory();
        files.add(&PART, &KEY, b"part", DAY, || true).unwrap();
        assert_eq!(files.erase(&PART, &[3; 16]), Err(Error::NotFound));
        assert!(files.read(&PART, DAY).is_ok());
        assert_eq!(files.erase(&PART, &KEY), Ok(()));
        assert_eq!(files.read(&PART, DAY), Err(Error::NotFound));
    }

    #[test]
    fn it_survives_a_restart_and_stays_within_its_size() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("files.db");
        let mut files = Files::open(&path, 1 << 20).unwrap();
        files.add(&PART, &KEY, b"part", DAY, || true).unwrap();
        let mut add = |n| files.add(&[n; 16], &KEY, &[0; 200_000], DAY, || true);
        assert_eq!((10..30).find_map(|n| add(n).err()), Some(Error::Full));
        // Room comes back when something is erased.
        files.erase(&[10; 16], &KEY).unwrap();
        files
            .add(&[40; 16], &KEY, &[0; 200_000], DAY, || true)
            .unwrap();
        drop(files);
        let mut files = Files::open(&path, 1 << 20).unwrap();
        assert_eq!(files.read(&PART, DAY), Ok(b"part".to_vec()));
    }
}
