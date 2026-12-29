//! What the relay keeps on disk. See ADR 0012.
//!
//! When a method returns `Ok`, the change has reached the disk: a device deletes
//! its own copy of an envelope as soon as the relay accepts it.

use std::fs::OpenOptions;
use std::path::Path;
use std::time::{Duration, SystemTime};

use aws_lc_rs::digest::{SHA256, digest};
use rusqlite::{Connection, ErrorCode, OptionalExtension as _, TransactionBehavior, params};
use subtle::ConstantTimeEq as _;

pub type Id = [u8; 16];

/// Envelopes that one queue can hold.
pub const MAX_QUEUE_LEN: usize = 1024;
/// An envelope that nobody collects is deleted after this many days, and so is a slot.
pub const ENVELOPE_DAYS: u32 = 30;
/// A queue whose owner never returns is deleted after this many days.
pub const QUEUE_DAYS: u32 = 90;
/// A name that nobody renews is free again after this many days: as many as the queue it
/// leads to lasts. Not with [`Store::keep_names`].
pub const NAME_DAYS: u32 = QUEUE_DAYS;
/// Size limit of the whole database.
const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Each entry upgrades the database by one version. Only ever add to the end.
const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("schema_2.sql"),
    include_str!("schema_3.sql"),
];

#[derive(Debug, PartialEq)]
pub enum Error {
    /// No such queue, or the wrong read key. Kept together on purpose.
    NotFound,
    /// The queue exists with another read key.
    Taken,
    /// The client has used up its limits.
    NotAllowed,
    /// The queue, the database or the disk is full.
    Full,
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::DiskFull) => Self::Full,
            _ => Self::Database(error),
        }
    }
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

pub struct Store {
    connection: Connection,
    /// The last day on which expired data was deleted.
    cleaned: Option<u32>,
    names_last: bool,
}

impl Store {
    /// Names no longer expire: on this relay they are those of the users.
    pub fn keep_names(self) -> Self {
        Self {
            names_last: true,
            ..self
        }
    }

    /// Opens the database, creating it if missing. Only one relay can use it.
    pub fn open(path: &Path) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        create_file(path)?;
        Self::prepare(Connection::open(path)?)
    }

    /// Forgets everything when dropped, for tests.
    pub fn in_memory() -> Self {
        let connection = Connection::open_in_memory().expect("memory is available");
        Self::prepare(connection).expect("the schema is valid")
    }

    fn prepare(connection: Connection) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        Ok(Self {
            connection: prepare(connection, MIGRATIONS, MAX_BYTES)?,
            cleaned: None,
            names_last: false,
        })
    }

    /// Creates a queue and returns `true`, or `false` if it is already there with
    /// the same key. Asks `allowed` only if it has to add something.
    pub fn create(
        &mut self,
        queue: &Id,
        read_key: &Id,
        today: u32,
        allowed: impl FnOnce() -> bool,
    ) -> Result<bool> {
        self.clean(today)?;
        match self.owned(queue, read_key, today) {
            Ok(()) => return Ok(false),
            Err(Error::NotFound) if !allowed() => return Err(Error::NotAllowed),
            Err(Error::NotFound) => {}
            Err(error) => return Err(error),
        }
        let sql = "INSERT INTO queues (id, read_key, used) VALUES (?1, ?2, ?3)
                   ON CONFLICT DO NOTHING";
        let added =
            self.connection
                .prepare_cached(sql)?
                .execute(params![queue, hash(read_key), today])?;
        if added == 0 {
            return Err(Error::Taken);
        }
        Ok(true)
    }

    /// Stores an envelope. Repeating it while it is still here has no effect. Asks
    /// `allowed` only if it has to add something.
    pub fn deliver(
        &mut self,
        queue: &Id,
        id: &Id,
        payload: &[u8],
        today: u32,
        allowed: impl FnOnce() -> bool,
    ) -> Result<()> {
        self.clean(today)?;
        let sql = "SELECT (SELECT count(*) FROM envelopes WHERE queue = ?1),
                          EXISTS (SELECT 1 FROM envelopes WHERE queue = ?1 AND id = ?2)
                   FROM queues WHERE id = ?1";
        let (waiting, repeated): (usize, bool) = self
            .connection
            .prepare_cached(sql)?
            .query_row(params![queue, id], |row| {
                Ok((row.get::<_, u32>(0)? as usize, row.get(1)?))
            })
            .optional()?
            .ok_or(Error::NotFound)?;
        if repeated {
            return Ok(());
        }
        if waiting >= MAX_QUEUE_LEN {
            return Err(Error::Full);
        }
        if !allowed() {
            return Err(Error::NotAllowed);
        }
        let sql = "INSERT INTO envelopes (queue, id, arrived, payload) VALUES (?1, ?2, ?3, ?4)";
        self.connection
            .prepare_cached(sql)?
            .execute(params![queue, id, today, payload])?;
        Ok(())
    }

    /// The oldest envelope, which stays here until [`Store::confirm`].
    pub fn oldest(
        &mut self,
        queue: &Id,
        read_key: &Id,
        today: u32,
    ) -> Result<Option<(Id, Vec<u8>)>> {
        self.clean(today)?;
        self.owned(queue, read_key, today)?;
        let sql = "SELECT id, payload FROM envelopes WHERE queue = ?1 ORDER BY number LIMIT 1";
        let mut statement = self.connection.prepare_cached(sql)?;
        Ok(statement
            .query_row([queue], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?)
    }

    /// Deletes an envelope that its recipient has processed, if it is still here.
    pub fn confirm(&mut self, queue: &Id, read_key: &Id, id: &Id, today: u32) -> Result<()> {
        self.owned(queue, read_key, today)?;
        self.connection
            .prepare_cached("DELETE FROM envelopes WHERE queue = ?1 AND id = ?2")?
            .execute(params![queue, id])?;
        Ok(())
    }

    /// Deletes a queue and what is still in it.
    pub fn delete(&mut self, queue: &Id, read_key: &Id, today: u32) -> Result<()> {
        self.owned(queue, read_key, today)?;
        self.connection
            .prepare_cached("DELETE FROM queues WHERE id = ?1")?
            .execute([queue])?;
        Ok(())
    }

    /// Writes a slot if it is empty. Returns what it held already, or `None` if it now
    /// holds `payload`. Asks `allowed` only if it has to add something.
    pub fn claim(
        &mut self,
        slot: &Id,
        payload: &[u8],
        today: u32,
        allowed: impl FnOnce() -> bool,
    ) -> Result<Option<Vec<u8>>> {
        if let Some(held) = self.slot(slot, today)? {
            return Ok(Some(held));
        }
        if !allowed() {
            return Err(Error::NotAllowed);
        }
        self.connection
            .prepare_cached("INSERT INTO slots (id, arrived, payload) VALUES (?1, ?2, ?3)")?
            .execute(params![slot, today, payload])?;
        Ok(None)
    }

    /// What a slot holds. There is no key: its id is a secret of those who use it.
    pub fn slot(&mut self, slot: &Id, today: u32) -> Result<Option<Vec<u8>>> {
        self.clean(today)?;
        let sql = "SELECT payload FROM slots WHERE id = ?1";
        let mut statement = self.connection.prepare_cached(sql)?;
        Ok(statement.query_row([slot], |row| row.get(0)).optional()?)
    }

    /// Takes a name, or renews one that is held with `key` or `next`. From then on it is
    /// held with `next`. Returns whether it was free. Asks `allowed` only if it was.
    pub fn take_name(
        &mut self,
        name: &Id,
        (key, next): (&Id, &Id),
        payload: &[u8],
        today: u32,
        allowed: impl FnOnce() -> bool,
    ) -> Result<bool> {
        self.clean(today)?;
        let free = match self.holder(name)? {
            // Also with the next one: the answer to a change of key may have been lost.
            Some(held) if is_key(&held, key) || is_key(&held, next) => false,
            Some(_) => return Err(Error::Taken),
            None if !allowed() => return Err(Error::NotAllowed),
            None => true,
        };
        let sql = "INSERT INTO names (id, key, renewed, payload) VALUES (?1, ?2, ?3, ?4)
                   ON CONFLICT (id) DO UPDATE SET
                   key = excluded.key, renewed = excluded.renewed, payload = excluded.payload";
        self.connection
            .prepare_cached(sql)?
            .execute(params![name, hash(next), today, payload])?;
        Ok(free)
    }

    /// What whoever holds a name says about it.
    pub fn name(&mut self, name: &Id, today: u32) -> Result<Option<Vec<u8>>> {
        self.clean(today)?;
        let sql = "SELECT payload FROM names WHERE id = ?1";
        let mut statement = self.connection.prepare_cached(sql)?;
        Ok(statement.query_row([name], |row| row.get(0)).optional()?)
    }

    /// Makes a name free again.
    pub fn leave_name(&mut self, name: &Id, key: &Id, today: u32) -> Result<()> {
        self.clean(today)?;
        match self.holder(name)? {
            Some(held) if is_key(&held, key) => {}
            _ => return Err(Error::NotFound),
        }
        self.connection
            .prepare_cached("DELETE FROM names WHERE id = ?1")?
            .execute([name])?;
        Ok(())
    }

    /// The hash of the key that holds a name.
    fn holder(&self, name: &Id) -> Result<Option<[u8; 32]>> {
        let sql = "SELECT key FROM names WHERE id = ?1";
        let mut statement = self.connection.prepare_cached(sql)?;
        Ok(statement.query_row([name], |row| row.get(0)).optional()?)
    }

    /// Checks the read key and notes that the owner is still around.
    fn owned(&mut self, queue: &Id, read_key: &Id, today: u32) -> Result<()> {
        let (expected, used): ([u8; 32], u32) = self
            .connection
            .prepare_cached("SELECT read_key, used FROM queues WHERE id = ?1")?
            .query_row([queue], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?
            .ok_or(Error::NotFound)?;
        if !is_key(&expected, read_key) {
            return Err(Error::NotFound);
        }
        if used != today {
            self.connection
                .prepare_cached("UPDATE queues SET used = ?2 WHERE id = ?1")?
                .execute(params![queue, today])?;
        }
        Ok(())
    }

    /// Deletes what has expired, once a day.
    fn clean(&mut self, today: u32) -> Result<()> {
        if self.cleaned == Some(today) {
            return Ok(());
        }
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "DELETE FROM envelopes WHERE arrived < ?1",
            [today.saturating_sub(ENVELOPE_DAYS)],
        )?;
        transaction.execute(
            "DELETE FROM slots WHERE arrived < ?1",
            [today.saturating_sub(ENVELOPE_DAYS)],
        )?;
        transaction.execute(
            "DELETE FROM queues WHERE used < ?1",
            [today.saturating_sub(QUEUE_DAYS)],
        )?;
        if !self.names_last {
            transaction.execute(
                "DELETE FROM names WHERE renewed < ?1",
                [today.saturating_sub(NAME_DAYS)],
            )?;
        }
        transaction.commit()?;
        // Deleted data also leaves the log that SQLite keeps next to the database.
        self.connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        self.cleaned = Some(today);
        Ok(())
    }
}

/// Creates an empty database that only this user can read.
pub(crate) fn create_file(path: &Path) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    // SQLite gives its other files the same permissions.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).map(drop)
}

/// Takes the database for this program alone, and brings it to the last version.
pub(crate) fn prepare(
    mut connection: Connection,
    migrations: &[&str],
    max_bytes: u64,
) -> std::result::Result<Connection, Box<dyn std::error::Error>> {
    connection.busy_timeout(Duration::ZERO)?;
    connection.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    // Wait for the disk at every commit.
    connection.pragma_update(None, "synchronous", "FULL")?;
    // Overwrite what is deleted instead of only unlisting it.
    connection.pragma_update(None, "secure_delete", "ON")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    let page: i64 = connection.pragma_query_value(None, "page_size", |row| row.get(0))?;
    let pages = i64::try_from(max_bytes)? / page;
    connection.pragma_update(None, "max_page_count", pages)?;

    let transaction = connection.transaction_with_behavior(TransactionBehavior::Exclusive)?;
    let version = "user_version";
    let current: u32 = transaction.pragma_query_value(None, version, |row| row.get(0))?;
    let missing = migrations
        .get(current as usize..)
        .ok_or("the database was written by a newer version")?;
    for migration in missing {
        transaction.execute_batch(migration)?;
    }
    transaction.pragma_update(None, version, migrations.len() as u32)?;
    transaction.commit()?;
    Ok(connection)
}

/// Days since 1970.
pub fn today() -> u32 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    u32::try_from(now.unwrap_or_default().as_secs() / (24 * 60 * 60)).unwrap_or(u32::MAX)
}

/// The key is random, so a plain hash is enough: it cannot be guessed.
pub(crate) fn hash(read_key: &Id) -> [u8; 32] {
    let digest = digest(&SHA256, read_key);
    digest.as_ref().try_into().expect("SHA-256 has 32 bytes")
}

fn is_key(expected: &[u8; 32], key: &Id) -> bool {
    expected.ct_eq(&hash(key)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn always() -> bool {
        true
    }

    const QUEUE: Id = [1; 16];
    const KEY: Id = [2; 16];
    const DAY: u32 = 20_000;

    fn ids(store: &mut Store, today: u32) -> Option<Id> {
        store.oldest(&QUEUE, &KEY, today).unwrap().map(|(id, _)| id)
    }

    #[test]
    fn everything_survives_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("relay.db");
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.create(&QUEUE, &KEY, DAY, always), Ok(true));
        for id in [[8; 16], [7; 16], [9; 16]] {
            store.deliver(&QUEUE, &id, &id, DAY, always).unwrap();
        }
        store.confirm(&QUEUE, &KEY, &[8; 16], DAY).unwrap();
        assert!(Store::open(&path).is_err(), "two relays on one database");
        drop(store);

        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.create(&QUEUE, &KEY, DAY, always), Ok(false));
        let first = store.oldest(&QUEUE, &KEY, DAY).unwrap();
        assert_eq!(first, Some(([7; 16], vec![7; 16])));
        store.confirm(&QUEUE, &KEY, &[7; 16], DAY).unwrap();
        assert_eq!(ids(&mut store, DAY), Some([9; 16]));
    }

    #[test]
    fn envelopes_come_out_in_the_order_they_arrived() {
        let mut store = Store::in_memory();
        store.create(&QUEUE, &KEY, DAY, always).unwrap();
        // Ids are random, so their order must not matter.
        let order = [[9; 16], [3; 16], [7; 16], [1; 16]];
        for id in &order {
            store.deliver(&QUEUE, id, b"envelope", DAY, always).unwrap();
        }
        for id in &order {
            assert_eq!(ids(&mut store, DAY), Some(*id));
            store.confirm(&QUEUE, &KEY, id, DAY).unwrap();
        }
        assert_eq!(ids(&mut store, DAY), None);
    }

    #[test]
    fn uncollected_envelopes_expire() {
        let mut store = Store::in_memory();
        store.create(&QUEUE, &KEY, DAY, always).unwrap();
        store
            .deliver(&QUEUE, &[1; 16], b"old", DAY, always)
            .unwrap();
        store
            .deliver(&QUEUE, &[2; 16], b"new", DAY + 1, always)
            .unwrap();
        assert_eq!(ids(&mut store, DAY + ENVELOPE_DAYS), Some([1; 16]));
        assert_eq!(ids(&mut store, DAY + ENVELOPE_DAYS + 1), Some([2; 16]));
        assert_eq!(ids(&mut store, DAY + ENVELOPE_DAYS + 2), None);
    }

    #[test]
    fn a_slot_belongs_to_whoever_comes_first() {
        let mut store = Store::in_memory();
        let (slot, other) = ([1; 16], [2; 16]);
        assert_eq!(store.slot(&slot, DAY), Ok(None));
        let refused = store.claim(&slot, b"first", DAY, || false);
        assert_eq!(refused, Err(Error::NotAllowed));
        assert_eq!(store.claim(&slot, b"first", DAY, always), Ok(None));
        let first = Ok(Some(b"first".to_vec()));
        assert_eq!(store.claim(&slot, b"second", DAY, always), first);
        assert_eq!(store.slot(&slot, DAY), first);
        assert_eq!(store.claim(&other, b"second", DAY, always), Ok(None));

        assert_eq!(store.slot(&slot, DAY + ENVELOPE_DAYS), first);
        assert_eq!(store.slot(&slot, DAY + ENVELOPE_DAYS + 1), Ok(None));
    }

    #[test]
    fn a_database_from_the_first_version_keeps_its_data() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("relay.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(MIGRATIONS[0]).unwrap();
        old.pragma_update(None, "user_version", 1).unwrap();
        let sql = "INSERT INTO queues (id, read_key, used) VALUES (?1, ?2, ?3)";
        old.execute(sql, params![QUEUE, hash(&KEY), DAY]).unwrap();
        drop(old);

        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.create(&QUEUE, &KEY, DAY, always), Ok(false));
        assert_eq!(store.claim(&[1; 16], b"x", DAY, always), Ok(None));
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.slot(&[1; 16], DAY), Ok(Some(b"x".to_vec())));
    }

    #[test]
    fn a_name_that_nobody_renews_is_free_again() {
        let (mut store, name) = (Store::in_memory(), [5; 16]);
        let mut take = |key, day| store.take_name(&name, (key, key), b"x", day, always);
        assert_eq!(take(&KEY, DAY), Ok(true));
        assert_eq!(take(&KEY, DAY + NAME_DAYS), Ok(false));
        let last = DAY + 2 * NAME_DAYS;
        assert_eq!(take(&[9; 16], last), Err(Error::Taken));
        assert_eq!(take(&[9; 16], last + 1), Ok(true));
        assert_eq!(store.name(&name, last + 1), Ok(Some(b"x".to_vec())));
    }

    #[test]
    fn the_names_of_users_last() {
        let (mut store, name) = (Store::in_memory().keep_names(), [5; 16]);
        let mut take = |key, day| store.take_name(&name, (key, key), b"x", day, always);
        assert_eq!(take(&KEY, DAY), Ok(true));
        let late = DAY + 100 * NAME_DAYS;
        assert_eq!(take(&[9; 16], late), Err(Error::Taken));
        assert_eq!(take(&KEY, late), Ok(false));
        // Until they delete themselves.
        store.leave_name(&name, &KEY, late).unwrap();
        assert_eq!(store.name(&name, late), Ok(None));
    }

    #[test]
    fn only_abandoned_queues_expire() {
        let mut store = Store::in_memory();
        store.create(&QUEUE, &KEY, DAY, always).unwrap();
        // The owner came back: the count starts again.
        let back = DAY + QUEUE_DAYS;
        assert_eq!(ids(&mut store, back), None);
        // Messages from others do not keep a queue alive.
        let last = back + QUEUE_DAYS;
        store.deliver(&QUEUE, &[1; 16], b"x", last, always).unwrap();
        let expired = store.deliver(&QUEUE, &[2; 16], b"x", last + 1, always);
        assert_eq!(expired, Err(Error::NotFound));
        assert_eq!(store.create(&QUEUE, &KEY, last + 1, always), Ok(true));
        assert_eq!(ids(&mut store, last + 1), None);
    }

    #[test]
    fn a_full_database_refuses_and_recovers() {
        let mut store = Store::in_memory();
        store.create(&QUEUE, &KEY, DAY, always).unwrap();
        let pages = "max_page_count";
        store.connection.pragma_update(None, pages, 46).unwrap();
        let mut stored = 0;
        let error = loop {
            match store.deliver(&QUEUE, &[stored; 16], &[0; 10_000], DAY, always) {
                Ok(()) => stored += 1,
                Err(error) => break error,
            }
        };
        assert_eq!(error, Error::Full);
        assert!(stored > 2);
        store.confirm(&QUEUE, &KEY, &[0; 16], DAY).unwrap();
        store
            .deliver(&QUEUE, &[99; 16], &[0; 10_000], DAY, always)
            .unwrap();
    }

    #[test]
    fn the_files_reveal_no_read_key_and_no_deleted_envelope() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("relay.db");
        let mut store = Store::open(&path).unwrap();
        store.create(&QUEUE, &KEY, DAY, always).unwrap();
        store
            .deliver(&QUEUE, &[3; 16], b"SOME-ENVELOPE", DAY, always)
            .unwrap();
        store.confirm(&QUEUE, &KEY, &[3; 16], DAY).unwrap();
        store.clean(DAY + 1).unwrap();

        for file in std::fs::read_dir(folder.path()).unwrap() {
            let file = file.unwrap();
            let bytes = std::fs::read(file.path()).unwrap();
            assert!(!bytes.windows(16).any(|w| w == KEY));
            assert!(!bytes.windows(13).any(|w| w == b"SOME-ENVELOPE"));
            #[cfg(unix)]
            {
                let permissions = file.metadata().unwrap().permissions();
                let mode = std::os::unix::fs::PermissionsExt::mode(&permissions);
                assert_eq!(mode & 0o777, 0o600, "{:?}", file.file_name());
            }
        }
    }

    #[test]
    fn a_newer_database_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("relay.db");
        let store = Store::open(&path).unwrap();
        let version = "user_version";
        store
            .connection
            .pragma_update(None, version, MIGRATIONS.len() as u32 + 1)
            .unwrap();
        drop(store);
        assert!(Store::open(&path).is_err());
    }
}
