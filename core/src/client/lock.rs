//! The code that keeps others out of the app while the device is unlocked. See ADR 0044.
//!
//! It is a door of the app, and not what protects the database: that is a key kept by the
//! system, because messages must be received while the app is locked.

use std::time::{Duration, SystemTime};

use pbkdf2::pbkdf2_hmac;
use rusqlite::{OptionalExtension as _, params};
use sha2::Sha256;
use subtle::ConstantTimeEq as _;

use super::{Client, at, now};
use crate::random::random_bytes;
use crate::store::Transaction;
use crate::{Error, Result};

/// So that trying codes is slow also for whoever has the database open: they may be those of
/// something else too.
const ROUNDS: u32 = 210_000;

/// How many wrong codes in a row have no consequence.
const FREE: u32 = 4;
const FIRST_WAIT: u64 = 30;
const LAST_WAIT: u64 = 60 * 60;

/// When the app locks, and what opens it besides the code.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lock {
    /// After how long without its owner. Zero as soon as they leave.
    pub after: Duration,
    /// Whether it is enough that the system recognises them, for example by a fingerprint.
    pub system: bool,
}

/// What a code has done.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    Right,
    Wrong,
    /// Too many were wrong. This one has not been looked at, and none will until then.
    Wait(SystemTime),
}

impl Client {
    /// `None` if the app is never locked.
    pub fn lock(&mut self) -> Result<Option<Lock>> {
        self.store.transaction(|db| {
            let sql = "SELECT after, system FROM app_lock";
            let row = |row: &rusqlite::Row| {
                Ok(Lock {
                    after: Duration::from_secs(row.get(0)?),
                    system: row.get(1)?,
                })
            };
            Ok(db.sql.query_row(sql, [], row).optional()?)
        })
    }

    /// Chooses the code, in place of the one before. Who asks for it must have opened the app
    /// with that one: see [`Client::try_code`].
    pub fn set_code(&mut self, code: &str, lock: Lock) -> Result<()> {
        let digits = code.bytes().all(|byte| byte.is_ascii_digit());
        if !digits || !(4..=32).contains(&code.len()) {
            return Err(Error::InvalidLockCode);
        }
        let salt = random_bytes::<16>()?;
        let hash = derive(code, &salt);
        self.store.transaction(|db| {
            let sql = "INSERT OR REPLACE INTO app_lock (salt, hash, after, system)
                       VALUES (?1, ?2, ?3, ?4)";
            let params = params![salt, hash, lock.after.as_secs(), lock.system];
            db.sql.execute(sql, params)?;
            Ok(())
        })
    }

    /// Changes when the app locks and what opens it, but not the code.
    pub fn set_lock(&mut self, lock: Lock) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "UPDATE app_lock SET after = ?1, system = ?2";
            db.sql
                .execute(sql, params![lock.after.as_secs(), lock.system])?;
            Ok(())
        })
    }

    pub fn remove_code(&mut self) -> Result<()> {
        self.store.transaction(|db| {
            db.sql.execute("DELETE FROM app_lock", [])?;
            Ok(())
        })
    }

    /// Whether this is the code. Without one, any is right.
    pub fn try_code(&mut self, code: &str) -> Result<Answer> {
        self.store.transaction(|db| try_code(db, code, now()))
    }
}

fn try_code(db: &Transaction, code: &str, now: u64) -> Result<Answer> {
    let sql = "SELECT salt, hash, failures, until FROM app_lock";
    let row = db.sql.query_row(sql, [], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    });
    let Some(row) = row.optional()? else {
        return Ok(Answer::Right);
    };
    let (salt, hash, failures, until): ([u8; 16], [u8; 32], u32, u64) = row;
    // If the clock has gone back it could take forever, so not longer than it can last.
    if until > now && until - now <= LAST_WAIT {
        return Ok(Answer::Wait(at(until)));
    }
    if bool::from(derive(code, &salt).ct_eq(&hash)) {
        let sql = "UPDATE app_lock SET failures = 0, until = 0";
        db.sql.execute(sql, [])?;
        return Ok(Answer::Right);
    }
    let failures = failures.saturating_add(1);
    // Twice as long each time.
    let wait = failures.checked_sub(FREE + 1).map(|times| {
        let times = 1u64.checked_shl(times).unwrap_or(u64::MAX);
        FIRST_WAIT.saturating_mul(times).min(LAST_WAIT)
    });
    let until = now + wait.unwrap_or(0);
    let sql = "UPDATE app_lock SET failures = ?1, until = ?2";
    db.sql.execute(sql, params![failures, until])?;
    Ok(match wait {
        Some(_) => Answer::Wait(at(until)),
        None => Answer::Wrong,
    })
}

fn derive(code: &str, salt: &[u8]) -> [u8; 32] {
    let mut hash = [0; 32];
    pbkdf2_hmac::<Sha256>(code.as_bytes(), salt, ROUNDS, &mut hash);
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn guessing_the_code_takes_longer_and_longer() {
        let mut client = Client::open(Store::in_memory().unwrap()).unwrap();
        assert_eq!(client.lock(), Ok(None));
        assert_eq!(client.try_code(""), Ok(Answer::Right));
        let mut lock = Lock {
            after: Duration::from_secs(60),
            system: false,
        };
        for wrong in ["123", "12a4", "", "١٢٣٤", &"1".repeat(33)] {
            let refused = client.set_code(wrong, lock);
            assert_eq!(refused, Err(Error::InvalidLockCode));
        }
        client.set_code("1234", lock).unwrap();
        assert_eq!(client.lock(), Ok(Some(lock)));
        assert_eq!(client.try_code("1234"), Ok(Answer::Right));

        let mut attempt = |code: &str, now| {
            let work = |db: &Transaction| try_code(db, code, now);
            client.store.transaction(work).unwrap()
        };
        let mut now = now();
        for _ in 0..FREE {
            assert_eq!(attempt("0000", now), Answer::Wrong);
        }
        for wait in [30, 60, 120, 240, 480, 960, 1920, 3600, 3600] {
            assert_eq!(attempt("0000", now), Answer::Wait(at(now + wait)));
            // Not even the right one, and asking does not make it longer.
            let last = now + wait - 1;
            assert_eq!(attempt("1234", last), Answer::Wait(at(now + wait)));
            now += wait;
        }
        // The clock was years ahead, and is right again.
        assert_eq!(
            attempt("0000", now + (1 << 28)),
            Answer::Wait(at(now + (1 << 28) + 3600))
        );
        assert_eq!(attempt("1234", now), Answer::Right);
        assert_eq!(attempt("0000", now), Answer::Wrong);

        lock.system = true;
        client.set_lock(lock).unwrap();
        assert_eq!(client.lock(), Ok(Some(lock)));
        assert_eq!(client.try_code("1234"), Ok(Answer::Right));
        client.remove_code().unwrap();
        assert_eq!(client.lock(), Ok(None));
    }
}
