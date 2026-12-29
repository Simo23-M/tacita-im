//! Telling the other side that its messages have arrived on this device. See ADR 0035.
//!
//! Only in chats between two people: in a group everyone would have to tell everyone. It
//! says that the device has the message, and never that someone has read it.

use rusqlite::{OptionalExtension as _, params};

use super::{check_writable, company, enqueue};
use crate::content::{Content, MessageId};
use crate::device::ConversationId;
use crate::store::Transaction;
use crate::{Error, Result};

/// The most that go in one envelope, where they take a kilobyte or two.
const TOGETHER: u32 = 100;

/// Notes that a message has arrived. The receipt leaves after everything else, so that
/// those of several messages can go together.
pub(super) fn owe(db: &Transaction, conversation: &ConversationId, id: MessageId) -> Result<()> {
    // A company does not need to know when this device is on.
    if !are_on(db)? || company::is_theirs(db, conversation)? {
        return Ok(());
    }
    let sql = "INSERT INTO receipts (conversation, id) VALUES (?1, ?2)";
    db.sql
        .execute(sql, params![conversation.as_bytes(), id.to_bytes()])?;
    Ok(())
}

/// Queues the receipts of one chat. Returns `false` if there is nothing left to confirm.
pub(super) fn send(db: &Transaction) -> Result<bool> {
    let sql = "SELECT conversation FROM receipts ORDER BY number LIMIT 1";
    let next = db.sql.query_row(sql, [], |row| row.get(0)).optional()?;
    let Some(conversation) = next.map(ConversationId::from_bytes) else {
        return Ok(false);
    };
    let sql = "DELETE FROM receipts WHERE number IN
               (SELECT number FROM receipts WHERE conversation = ?1 ORDER BY number LIMIT ?2)
               RETURNING id";
    let ids = db
        .sql
        .prepare(sql)?
        .query_map(params![conversation.as_bytes(), TOGETHER], |row| {
            row.get(0).map(MessageId::from_bytes)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    match check_writable(db, &conversation) {
        Ok(()) => enqueue(db, &conversation, &Content::Arrived(ids)).map(|_| true),
        // Nobody to tell any more.
        Err(Error::Closed | Error::NotConnected) => Ok(true),
        Err(error) => Err(error),
    }
}

/// The other device has these. Whatever else it names is ignored.
pub(super) fn received(
    db: &Transaction,
    conversation: &ConversationId,
    ids: &[MessageId],
) -> Result<()> {
    let sql = "UPDATE messages SET arrived = 1
               WHERE conversation = ?1 AND id = ?2 AND outgoing";
    let mut update = db.sql.prepare(sql)?;
    for id in ids {
        update.execute(params![conversation.as_bytes(), id.to_bytes()])?;
    }
    Ok(())
}

pub(super) fn are_on(db: &Transaction) -> Result<bool> {
    let sql = "SELECT receipts FROM profile";
    Ok(db.sql.query_row(sql, [], |row| row.get(0))?)
}

pub(super) fn set_on(db: &Transaction, on: bool) -> Result<()> {
    db.sql.execute("UPDATE profile SET receipts = ?1", [on])?;
    if !on {
        db.sql.execute("DELETE FROM receipts", [])?;
    }
    Ok(())
}
