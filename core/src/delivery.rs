//! Surviving a bad connection.
//!
//! The network may lose, repeat or reorder envelopes. The sender keeps each one
//! until the relay confirms it, and the recipient ignores repeats.

use rusqlite::params;

use crate::address::QueueAddress;
use crate::mailbox::Destination;
use crate::random::random_bytes;
use crate::store::Transaction;
use crate::{Error, Result};

/// How many received ids an [`Inbox`] remembers. Repeats arrive soon after the
/// original, and MLS rejects an older one anyway, so forgetting is safe. Without
/// a limit a stranger could fill the disk.
const REMEMBERED_IDS: i64 = 4096;

/// Random, chosen by the sender. The same envelope keeps its id when resent.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct EnvelopeId([u8; 16]);

impl EnvelopeId {
    pub fn random() -> Result<Self> {
        random_bytes().map(Self)
    }

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

/// What a relay handles: where it goes and a payload it cannot read.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Envelope {
    pub id: EnvelopeId,
    pub to: QueueAddress,
    pub payload: Vec<u8>,
}

/// Leaves out the texts of chats that the other side has closed. They stay in the
/// history as not sent.
const SENDABLE: &str = "FROM outbox WHERE NOT EXISTS (
    SELECT 1 FROM messages JOIN conversations ON conversation = conversations.id
    WHERE messages.number = outbox.message AND closed)";

/// Envelopes waiting for the relay's confirmation.
pub struct Outbox<'a>(&'a Transaction<'a>);

impl<'a> Outbox<'a> {
    pub fn new(db: &'a Transaction<'a>) -> Self {
        Self(db)
    }

    /// Seals a message, queues it and returns the id it was given. Sealing happens
    /// here so that nothing can leave the device without it.
    pub fn push(&self, to: &Destination, message: &[u8]) -> Result<EnvelopeId> {
        let id = EnvelopeId::random()?;
        self.0.sql.execute(
            "INSERT INTO outbox (id, address, payload) VALUES (?1, ?2, ?3)",
            params![id.0, to.address().to_string(), to.seal(message)?],
        )?;
        Ok(id)
    }

    /// The next envelope to send, passing over those for the addresses in `skip`.
    /// Sending does not remove it: only [`Outbox::confirm`] does.
    pub fn oldest(&self, skip: &[QueueAddress]) -> Result<Option<Envelope>> {
        let sql = format!("SELECT id, address {SENDABLE} ORDER BY number");
        let mut statement = self.0.sql.prepare(&sql)?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let address: String = row.get(1)?;
            let to: QueueAddress = address.parse().map_err(|_| Error::Damaged)?;
            if skip.contains(&to) {
                continue;
            }
            let id = row.get(0)?;
            let sql = "SELECT payload FROM outbox WHERE id = ?1";
            return Ok(Some(Envelope {
                id: EnvelopeId(id),
                to,
                payload: self.0.sql.query_row(sql, [id], |row| row.get(0))?,
            }));
        }
        Ok(None)
    }

    pub fn count(&self) -> Result<usize> {
        let sql = format!("SELECT count(*) {SENDABLE}");
        Ok(self.0.sql.query_row(&sql, [], |row| row.get(0))?)
    }

    /// Forgets a delivered envelope. Returns `false` if the id is not pending,
    /// which is normal when a confirmation arrives twice.
    pub fn confirm(&self, id: EnvelopeId) -> Result<bool> {
        let sql = "UPDATE messages SET delivered = 1
                   WHERE number = (SELECT message FROM outbox WHERE id = ?1)";
        self.0.sql.execute(sql, [id.0])?;
        let sql = "DELETE FROM outbox WHERE id = ?1";
        Ok(self.0.sql.execute(sql, [id.0])? > 0)
    }

    /// For the envelopes that remain after their chat is gone, such as the notice
    /// that it was closed: worth sending, but not worth insisting.
    pub fn orphan(&self, to: &QueueAddress) -> Result<()> {
        let sql = "UPDATE outbox SET orphan = 1 WHERE address = ?1";
        self.0.sql.execute(sql, [to.to_string()])?;
        Ok(())
    }

    /// Forgets an envelope whose queue does not exist, but only if its chat is gone
    /// too. Otherwise returns `false`: the owner may be back and create it again.
    pub fn give_up(&self, id: EnvelopeId) -> Result<bool> {
        let sql = "DELETE FROM outbox WHERE id = ?1 AND orphan";
        Ok(self.0.sql.execute(sql, [id.0])? > 0)
    }
}

/// Remembers what was received recently.
pub struct Inbox<'a>(&'a Transaction<'a>);

impl<'a> Inbox<'a> {
    pub fn new(db: &'a Transaction<'a>) -> Self {
        Self(db)
    }

    /// Whether this envelope was already processed.
    pub fn is_duplicate(&self, id: EnvelopeId) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM inbox WHERE id = ?1)";
        Ok(self.0.sql.query_row(sql, [id.0], |row| row.get(0))?)
    }

    /// Records an envelope. Do it in the transaction that saves its effects, or
    /// a crash in between would lose the message or show it twice.
    pub fn mark_processed(&self, id: EnvelopeId) -> Result<()> {
        let sql = "INSERT OR IGNORE INTO inbox (id) VALUES (?1)";
        self.0.sql.execute(sql, [id.0])?;
        let sql = "DELETE FROM inbox WHERE number <= (SELECT max(number) FROM inbox) - ?1";
        self.0.sql.execute(sql, [REMEMBERED_IDS])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn the_inbox_forgets_the_oldest_id_when_full() {
        let id = |n: i64| EnvelopeId::from_bytes(i128::from(n).to_be_bytes());
        let work = |db: &Transaction| {
            let inbox = Inbox::new(db);
            for n in 0..REMEMBERED_IDS {
                inbox.mark_processed(id(n))?;
            }
            // Marking twice must not use up a second place.
            inbox.mark_processed(id(0))?;
            assert!(inbox.is_duplicate(id(0))?);

            inbox.mark_processed(id(REMEMBERED_IDS))?;
            assert!(!inbox.is_duplicate(id(0))?);
            assert!(inbox.is_duplicate(id(1))?);
            assert!(inbox.is_duplicate(id(REMEMBERED_IDS))?);
            let kept = db
                .sql
                .query_row("SELECT count(*) FROM inbox", [], |row| row.get(0));
            assert_eq!(kept, Ok(REMEMBERED_IDS));
            Ok(())
        };
        Store::in_memory().unwrap().transaction(work).unwrap();
    }
}
