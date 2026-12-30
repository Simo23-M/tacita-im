//! Writing to someone who cannot be written to yet: they have not used the invite, or not
//! accepted the request. What is written waits on this device, and leaves in order as soon
//! as they join. See ADR 0026.

use std::time::{Duration, SystemTime};

use rusqlite::params;

use super::{
    Author, Client, MAX_TEXT, Message, check_writable, company, conversation_on, files, now,
    record_at, requests, set_id, timer,
};
use crate::address::QueueId;
use crate::content::{Content, MessageId};
use crate::delivery::EnvelopeId;
use crate::device::ConversationId;
use crate::mailbox::Mailbox;
use crate::store::Transaction;
use crate::{Error, Result};

impl Client {
    /// Writes a text in a chat, even if nobody has joined it yet.
    pub fn write(&mut self, queue: QueueId, text: &str) -> Result<()> {
        if text.len() > MAX_TEXT {
            return Err(Error::TooLong);
        }
        let content = Content::Text(text.to_owned());
        self.store.transaction(|db| write(db, queue, content))
    }

    /// Deletes something written in a chat before the other side joined: the number is that
    /// from [`Client::drafts`]. If it travels with a request, it has left already.
    pub fn forget_draft(&mut self, queue: QueueId, number: i64) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "DELETE FROM drafts WHERE mailbox = ?1 AND number = -?2";
            db.sql.execute(sql, params![queue.to_bytes(), number])?;
            Ok(())
        })
    }

    /// What was written in a chat and waits for the other side to join, oldest first. It
    /// comes after [`Client::history`]. The numbers are negative, to differ from those there.
    pub fn drafts(&mut self, queue: QueueId) -> Result<Vec<Message>> {
        self.store.transaction(|db| read(db, queue))
    }
}

/// Writes in a chat, or keeps it for when someone has joined.
pub(super) fn write(db: &Transaction, queue: QueueId, content: Content) -> Result<()> {
    if let Some(conversation) = conversation_on(db, queue)? {
        match check_writable(db, &conversation) {
            Err(Error::NotConnected) if !is_group(db, queue)? => {}
            // Groups have no destination, and their own reasons to refuse.
            _ => return super::send(db, &conversation, content),
        }
    }
    if Mailbox::load(db, queue)?.is_none() || requests::is_public(db, queue)? {
        return Err(Error::UnknownConversation);
    }
    if is_group(db, queue)? {
        return Err(Error::NotConnected);
    }
    if company::is_ours(db)? {
        return Err(Error::MustWait);
    }
    add(db, queue, &content, None)
}

/// Keeps a text. `sent` says what carries it, if it has already left.
pub(super) fn add(
    db: &Transaction,
    queue: QueueId,
    content: &Content,
    sent: Option<(EnvelopeId, MessageId)>,
) -> Result<()> {
    let sql = "INSERT INTO drafts (mailbox, time, content, envelope, id)
               VALUES (?1, ?2, ?3, ?4, ?5)";
    let (envelope, id) = sent.unzip();
    let (envelope, id) = (
        envelope.map(EnvelopeId::to_bytes),
        id.map(MessageId::to_bytes),
    );
    let params = params![queue.to_bytes(), now(), content.encode(), envelope, id];
    db.sql.execute(sql, params)?;
    Ok(())
}

pub(super) fn read(db: &Transaction, queue: QueueId) -> Result<Vec<Message>> {
    let sql = "SELECT number, time, content,
                      envelope IS NULL OR envelope IN (SELECT id FROM outbox)
               FROM drafts WHERE mailbox = ?1 ORDER BY number";
    db.sql
        .prepare(sql)?
        .query_map([queue.to_bytes()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .map(|row| {
            let (number, seconds, content, waiting): (i64, _, Vec<u8>, bool) = row?;
            Ok(Message {
                number: -number,
                outgoing: true,
                sender: None,
                id: None,
                arrived: (!waiting).then_some(false),
                waiting,
                time: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
                content: Content::decode(&content).map_err(|_| Error::Damaged)?,
                edited: false,
                file: None,
                reactions: Vec::new(),
                votes: Vec::new(),
            })
        })
        .collect()
}

/// The other side can be written to: moves what was waiting to the history, and sends it. A
/// company sends what it may, and the rest after they have written.
pub(super) fn leave(db: &Transaction, conversation: &ConversationId) -> Result<()> {
    let sql = "SELECT number, drafts.time, content, envelope IS NOT NULL, drafts.id
               FROM drafts JOIN conversations USING (mailbox)
               WHERE conversations.id = ?1 ORDER BY number";
    let drafts = db
        .sql
        .prepare(sql)?
        .query_map([conversation.as_bytes()], |row| {
            let id = row.get::<_, Option<_>>(4)?.map(MessageId::from_bytes);
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, id))
        })?
        .collect::<rusqlite::Result<Vec<(i64, u64, Vec<u8>, bool, _)>>>()?;
    for (number, time, content, sent, id) in drafts {
        if !sent && company::left_to_us(db, conversation)? == Some(0) {
            break;
        }
        let content = Content::decode(&content).map_err(|_| Error::Damaged)?;
        let content = match sent {
            true => content,
            false => timer::dressed(db, conversation, content)?,
        };
        let message = record_at(db, conversation, Author::Me, &content, time)?;
        if !sent {
            files::send(db, conversation, message, &content)?;
        } else if let Some(id) = id {
            set_id(db, message, id)?;
        }
        db.sql
            .execute("DELETE FROM drafts WHERE number = ?1", [number])?;
    }
    Ok(())
}

/// Deletes what was waiting, and the request if it has not left yet.
pub(super) fn forget(db: &Transaction, queue: QueueId) -> Result<()> {
    let sql = "DELETE FROM outbox WHERE id IN (SELECT envelope FROM drafts WHERE mailbox = ?1)";
    db.sql.execute(sql, [queue.to_bytes()])?;
    let sql = "DELETE FROM drafts WHERE mailbox = ?1";
    db.sql.execute(sql, [queue.to_bytes()])?;
    Ok(())
}

fn is_group(db: &Transaction, queue: QueueId) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM groups WHERE mailbox = ?1 AND kind = 0)";
    Ok(db
        .sql
        .query_row(sql, [queue.to_bytes()], |row| row.get(0))?)
}
