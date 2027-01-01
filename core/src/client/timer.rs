//! Messages that disappear after a time. See ADR 0044.
//!
//! Each message says how long it lasts, and each device removes it by itself: for whoever
//! wrote it the time starts then, and for the others when they read it. What applies to the
//! next ones belongs to the chat. Between two people either decides, and in a group its
//! administrators.

use std::num::NonZeroU32;
use std::time::SystemTime;

use rusqlite::params;

use super::groups::Membership;
use super::{Author, Client, acts, at, check_writable, conversation_on, enqueue, now, record};
use crate::address::QueueId;
use crate::content::{Content, Note};
use crate::device::groups::Change;
use crate::device::{ConversationId, Device};
use crate::store::Transaction;
use crate::{Error, Result};

/// The longest time that can be chosen, in seconds: a year.
pub const MAX_LASTING: u32 = 365 * 24 * 60 * 60;

/// What [`Client::expire`] has done.
#[derive(PartialEq, Eq, Debug)]
pub struct Expired {
    /// Chats that have lost messages, each once.
    pub chats: Vec<ConversationId>,
    /// When there will be something to do again, if nothing changes.
    pub next: Option<SystemTime>,
}

impl Client {
    /// Chooses how long the next messages of a chat last, in seconds, or forever with `None`.
    /// In a group it takes effect once the relay has accepted it, and fails with
    /// [`Error::OldMembers`] if someone has a version that would not understand.
    pub fn set_lasting(&mut self, queue: QueueId, lasting: Option<NonZeroU32>) -> Result<()> {
        let seconds = seconds(lasting);
        if seconds > MAX_LASTING {
            return Err(Error::TooLong);
        }
        self.store.transaction(|db| {
            let chat = conversation_on(db, queue)?.ok_or(Error::UnknownConversation)?;
            let Some(group) = Membership::find(db, &chat)? else {
                check_writable(db, &chat)?;
                if of(db, &chat)? != lasting {
                    changed(db, &chat, Author::Me, seconds)?;
                    enqueue(db, &chat, &Content::Lasting(seconds))?;
                }
                return Ok(());
            };
            let device = Device::open(db)?;
            if !group.roster(db, &device)?.is_admin(&device.person()) {
                return Err(Error::NotAllowed);
            }
            if !device.knows_timers(&group.id)? {
                return Err(Error::OldMembers);
            }
            group.change(db, &device, &Change::Lasting(seconds))
        })
    }

    /// Removes the messages whose time is over. Call it again at [`Expired::next`], and when
    /// something is read or written.
    pub fn expire(&mut self) -> Result<Expired> {
        self.store.transaction(expire)
    }
}

pub(super) fn expire(db: &Transaction) -> Result<Expired> {
    // Whoever still has to send a file waits for it to leave.
    let waiting = "SELECT message FROM files WHERE state = 0";
    let sql = format!(
        "SELECT number, conversation FROM messages
         WHERE expires <= ?1 AND number NOT IN ({waiting}) ORDER BY number"
    );
    let due = db
        .sql
        .prepare(&sql)?
        .query_map([now()], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(i64, Vec<u8>)>>>()?;
    let mut chats = Vec::new();
    for (number, chat) in due {
        acts::remove(db, number)?;
        let chat = ConversationId::from_bytes(chat);
        if !chats.contains(&chat) {
            chats.push(chat);
        }
    }
    let sql = format!("SELECT min(expires) FROM messages WHERE number NOT IN ({waiting})");
    let next: Option<u64> = db.sql.query_row(&sql, [], |row| row.get(0))?;
    let next = next.map(at);
    Ok(Expired { chats, next })
}

fn seconds(lasting: Option<NonZeroU32>) -> u32 {
    lasting.map_or(0, NonZeroU32::get)
}

/// How long the messages written in a chat now last.
pub(super) fn of(db: &Transaction, chat: &ConversationId) -> Result<Option<NonZeroU32>> {
    let sql = "SELECT lasting FROM conversations WHERE id = ?1";
    let lasting = db.sql.query_row(sql, [chat.as_bytes()], |row| row.get(0))?;
    Ok(NonZeroU32::new(lasting))
}

/// Someone has changed it in a chat between two people.
pub(super) fn changed(
    db: &Transaction,
    chat: &ConversationId,
    author: Author,
    seconds: u32,
) -> Result<()> {
    let seconds = seconds.min(MAX_LASTING);
    if self::seconds(of(db, chat)?) != seconds {
        set(db, chat, seconds)?;
        record(db, chat, author, &Content::Note(Note::Lasting(seconds)))?;
    }
    Ok(())
}

/// Notes how long the next messages last. For groups, their rules decide.
pub(super) fn set(db: &Transaction, chat: &ConversationId, seconds: u32) -> Result<()> {
    let sql = "UPDATE conversations SET lasting = ?2 WHERE id = ?1";
    db.sql.execute(sql, params![chat.as_bytes(), seconds])?;
    Ok(())
}

/// Something about to be written, with what the chat adds to it.
pub(super) fn dressed(
    db: &Transaction,
    chat: &ConversationId,
    content: Content,
) -> Result<Content> {
    let lasting = of(db, chat)?;
    Ok(match lasting {
        Some(_) if content.is_said() => content.with_extras(|extras| extras.lasting = lasting),
        _ => content,
    })
}

/// The time starts for what has been read in a chat.
pub(super) fn start(db: &Transaction, chat: &ConversationId) -> Result<()> {
    let sql = "UPDATE messages SET expires = ?2 + lasting
               WHERE conversation = ?1 AND lasting > 0 AND expires IS NULL
                     AND number <= (SELECT seen FROM mailboxes JOIN conversations
                                    ON mailbox = queue WHERE id = ?1)";
    db.sql.execute(sql, params![chat.as_bytes(), now()])?;
    Ok(())
}

/// How a message is saved: how long it lasts, and when it disappears if that is known.
pub(super) fn columns(content: &Content, ours: bool, from: u64) -> (u32, Option<u64>) {
    let lasting = seconds(content.extras().and_then(|extras| extras.lasting));
    let expires = (ours && lasting > 0).then(|| from.saturating_add(lasting.into()));
    (lasting, expires)
}
