//! The encrypted database that holds everything a device must remember.
//!
//! See ADR 0010. Two rules make it safe:
//!
//! - What belongs together is saved together, in one [`Store::transaction`]. After
//!   a crash either all of it happened or none.
//! - A transaction is on the disk before anything based on it is sent. Otherwise a
//!   power cut could bring back old keys, and MLS would use one of them twice.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use openmls_sqlite_storage::SqliteStorageProvider;
use rusqlite::{Connection, TransactionBehavior};

use crate::address::RelayAddress;
use crate::domain::{self, Verify};
use crate::{Error, Result};

/// Each entry upgrades the database by one version, and the first creates it.
/// Only ever add to the end. OpenMLS upgrades its own tables by itself.
const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("schema_2.sql"),
    include_str!("schema_3.sql"),
    include_str!("schema_4.sql"),
    include_str!("schema_5.sql"),
    include_str!("schema_6.sql"),
    include_str!("schema_7.sql"),
    include_str!("schema_8.sql"),
    include_str!("schema_9.sql"),
    include_str!("schema_10.sql"),
    include_str!("schema_11.sql"),
    include_str!("schema_12.sql"),
    include_str!("schema_13.sql"),
    include_str!("schema_14.sql"),
    include_str!("schema_15.sql"),
    include_str!("schema_16.sql"),
    include_str!("schema_17.sql"),
    include_str!("schema_18.sql"),
    include_str!("schema_19.sql"),
    include_str!("schema_20.sql"),
];

/// What unlocks the database. Deliberately without `Debug`.
pub enum Secret {
    /// A random key kept by the system, such as Android Keystore or iOS Keychain.
    Key([u8; 32]),
    /// Something a person types. SQLCipher derives the key from it, slowly
    /// (PBKDF2-HMAC-SHA512, 256,000 rounds) to make guessing expensive.
    Passphrase(String),
}

pub struct Store {
    connection: Connection,
    /// How to verify domains: another way only in tests, which cannot sign for a real one.
    pub(crate) verify: Verify,
    /// The relay where everyone is registered. See ADR 0041.
    pub(crate) global: Option<RelayAddress>,
}

/// Work that is saved as a whole or not at all. Outside the core it can only be
/// passed on.
pub struct Transaction<'a> {
    pub(crate) sql: rusqlite::Transaction<'a>,
    pub(crate) verify: Verify,
    pub(crate) global: Option<&'a RelayAddress>,
}

impl Store {
    /// Opens the database, creating it if the file does not exist. Only one
    /// program can have it open at a time.
    pub fn open(path: &Path, secret: &Secret) -> Result<Self> {
        Self::prepare(connect(path)?, secret)
    }

    /// A database that disappears when dropped, for tests.
    pub fn in_memory() -> Result<Self> {
        Self::prepare(connect(Path::new(IN_MEMORY))?, &Secret::Key([0; 32]))
    }

    fn prepare(connection: Connection, secret: &Secret) -> Result<Self> {
        unlock(&connection, secret)?;
        connection.busy_timeout(Duration::ZERO)?;
        connection.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
        // Wait for the disk at every commit.
        connection.pragma_update(None, "synchronous", "FULL")?;
        // Overwrite deleted data. Used keys must be gone, not just unlisted.
        connection.pragma_update(None, "secure_delete", "ON")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        // The first real access: takes the lock and fails if the key is wrong.
        connection.execute_batch("BEGIN EXCLUSIVE; COMMIT")?;

        let mut store = Self {
            connection,
            verify: domain::verify,
            global: None,
        };
        store.upgrade(MIGRATIONS)?;
        Ok(store)
    }

    fn upgrade(&mut self, migrations: &[&str]) -> Result<()> {
        let version = "user_version";
        let current: usize = self
            .connection
            .pragma_query_value(None, version, |row| row.get(0))?;
        let missing = migrations.get(current..).ok_or(Error::NewerDatabase)?;

        SqliteStorageProvider::<crate::device::Json, _>::new(&mut self.connection)
            .run_migrations()
            .map_err(|error| migration_error(&error))?;
        self.transaction(|db| {
            missing
                .iter()
                .try_for_each(|sql| db.sql.execute_batch(sql))?;
            db.sql.pragma_update(None, version, migrations.len())?;
            Ok(())
        })
    }

    /// Runs `work` and saves what it did, or undoes everything if it fails.
    pub fn transaction<T>(&mut self, work: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let behavior = TransactionBehavior::Immediate;
        let transaction = Transaction {
            sql: self.connection.transaction_with_behavior(behavior)?,
            verify: self.verify,
            global: self.global.as_ref(),
        };
        // Leaving early drops the transaction, which undoes it.
        let result = work(&transaction)?;
        transaction.sql.commit()?;
        Ok(result)
    }
}

/// Finds the SQLite error inside. A full disk must not be reported as damage,
/// or people might delete a healthy database.
fn migration_error(mut error: &(dyn std::error::Error + 'static)) -> Error {
    while let Some(source) = error.source() {
        if let Some(rusqlite::Error::SqliteFailure(sqlite, _)) = source.downcast_ref() {
            return Error::Storage(sqlite.extended_code);
        }
        error = source;
    }
    Error::Damaged
}

/// What SQLite calls a database without a file.
const IN_MEMORY: &str = ":memory:";

/// One at a time. The first opening also prepares SQLCipher, but SQLite lets others
/// through before it has finished, and their keys would be refused.
fn connect(path: &Path) -> Result<Connection> {
    static OPENING: Mutex<()> = Mutex::new(());
    let _guard = OPENING.lock();
    Ok(Connection::open(path)?)
}

fn unlock(connection: &Connection, secret: &Secret) -> Result<()> {
    // Ordinary SQLite would ignore the key and write everything in the clear.
    connection
        .query_row("PRAGMA cipher_version", [], |row| row.get::<_, String>(0))
        .map_err(|_| Error::Crypto("find SQLCipher"))?;
    // It would print to the terminal when the passphrase is wrong.
    connection.pragma_update(None, "cipher_log_level", "NONE")?;
    let key = match secret {
        Secret::Key(key) => {
            let digits: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
            format!("x'{digits}'")
        }
        // SQLCipher treats an empty key as "do not encrypt".
        Secret::Passphrase(text) if text.is_empty() => return Err(Error::EmptyPassphrase),
        Secret::Passphrase(text) => text.clone(),
    };
    connection
        .pragma_update(None, "key", key)
        .map_err(|_| Error::Crypto("set the database key"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrades_once_and_refuses_a_newer_database() {
        let mut store = Store::in_memory().unwrap();
        let mut add = vec![""; MIGRATIONS.len()];
        add.push("CREATE TABLE added (x INTEGER)");
        store.upgrade(&add).unwrap();
        // Would fail if it created the table again.
        store.upgrade(&add).unwrap();
        assert_eq!(store.upgrade(MIGRATIONS), Err(Error::NewerDatabase));
    }

    #[test]
    fn a_failed_upgrade_changes_nothing() {
        let mut store = Store::in_memory().unwrap();
        let mut upgrade = vec![""; MIGRATIONS.len()];
        upgrade.push("CREATE TABLE added (x INTEGER)");
        let mut broken = upgrade.clone();
        broken.push("nonsense");
        assert!(store.upgrade(&broken).is_err());
        store.upgrade(&upgrade).unwrap();
    }

    #[test]
    fn a_database_from_the_first_version_keeps_its_data() {
        let connection = connect(Path::new(IN_MEMORY)).unwrap();
        unlock(&connection, &Secret::Key([0; 32])).unwrap();
        let mut store = Store {
            connection,
            verify: domain::verify,
            global: None,
        };
        store.upgrade(&MIGRATIONS[..1]).unwrap();
        let old = "INSERT INTO mailboxes (queue, relay, read_key, private_key, public_key)
                   VALUES (x'01', 'r', x'02', x'03', x'04');
                   INSERT INTO outbox (id, address, payload) VALUES (x'05', 'a', x'06')";
        store.connection.execute_batch(old).unwrap();

        store.upgrade(MIGRATIONS).unwrap();
        let sql = "SELECT name, message FROM mailboxes, outbox";
        let row = store.connection.query_row(sql, [], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))
        });
        assert_eq!(row, Ok((String::new(), None)));
    }

    #[test]
    fn messages_from_before_the_count_are_not_unread() {
        let connection = connect(Path::new(IN_MEMORY)).unwrap();
        unlock(&connection, &Secret::Key([0; 32])).unwrap();
        let mut store = Store {
            connection,
            verify: domain::verify,
            global: None,
        };
        store.upgrade(&MIGRATIONS[..2]).unwrap();
        let old = "INSERT INTO mailboxes (queue, relay, read_key, private_key, public_key)
                   VALUES (x'01', 'r', x'02', x'03', x'04');
                   INSERT INTO conversations (id, mailbox) VALUES (x'05', x'01');
                   INSERT INTO messages (number, conversation, outgoing, time, content)
                   VALUES (7, x'05', 0, 1, x'06')";
        store.connection.execute_batch(old).unwrap();

        store.upgrade(MIGRATIONS).unwrap();
        let sql = "SELECT seen FROM mailboxes";
        let seen = store.connection.query_row(sql, [], |row| row.get(0));
        // Later all the numbers moved up, to leave room for older messages.
        assert_eq!(seen, Ok((1_i64 << 40) + 7));
    }

    #[test]
    fn the_profile_and_the_relays_begin_with_what_was_used_last() {
        let connection = connect(Path::new(IN_MEMORY)).unwrap();
        unlock(&connection, &Secret::Key([0; 32])).unwrap();
        let mut store = Store {
            connection,
            verify: domain::verify,
            global: None,
        };
        store.upgrade(&MIGRATIONS[..10]).unwrap();
        for (queue, relay, name) in [
            (1, "a@one", "Ann"),
            (2, "a@two", "Anna"),
            (3, "a@one", ""),
            (4, "without-key", ""),
        ] {
            let sql = "INSERT INTO mailboxes
                       (queue, relay, read_key, private_key, public_key, own_name)
                       VALUES (?1, ?2, x'02', x'03', x'04', ?3)";
            let queue = vec![queue as u8];
            let row = rusqlite::params![queue, relay, name];
            store.connection.execute(sql, row).unwrap();
        }
        store.upgrade(MIGRATIONS).unwrap();
        let sql = "SELECT name, picture, receipts, (SELECT group_concat(address) FROM relays)
                   FROM profile";
        let row = store.connection.query_row(sql, [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        });
        let expected = ("Anna".into(), Vec::new(), true, "a@one,a@two".into());
        assert_eq!(row, Ok::<(String, Vec<u8>, bool, String), _>(expected));
    }

    #[test]
    fn durability_settings_are_active() {
        let store = Store::in_memory().unwrap();
        let get = |name| {
            store
                .connection
                .pragma_query_value(None, name, |r| r.get(0))
        };
        assert_eq!(get("synchronous"), Ok(2)); // FULL
        assert_eq!(get("secure_delete"), Ok(1));
        assert_eq!(get("foreign_keys"), Ok(1));
    }
}
