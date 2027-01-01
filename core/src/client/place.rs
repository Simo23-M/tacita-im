//! Where a chat is in the list: with the others, above them, or put away. Only this person
//! knows.

use rusqlite::params;

use super::{Client, LATEST, conversation_on, devices, now};
use crate::address::QueueId;
use crate::device::ConversationId;
use crate::store::Transaction;
use crate::sync::Sync;
use crate::{Error, Result};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Place {
    #[default]
    Listed,
    Pinned,
    /// It comes back when something is written there, unless it is muted.
    Archived,
}

impl Place {
    pub(crate) fn number(self) -> u8 {
        match self {
            Self::Listed => 0,
            Self::Pinned => 1,
            Self::Archived => 2,
        }
    }

    pub(crate) fn read(number: u8) -> Result<Self> {
        match number {
            0 => Ok(Self::Listed),
            1 => Ok(Self::Pinned),
            2 => Ok(Self::Archived),
            _ => Err(Error::Malformed),
        }
    }
}

impl Client {
    pub fn set_place(&mut self, queue: QueueId, place: Place) -> Result<()> {
        self.store.transaction(|db| {
            set(db, queue, place)?;
            match conversation_on(db, queue)? {
                Some(chat) => devices::tell(db, &Sync::Placed(chat, place)),
                None => Ok(()),
            }
        })
    }
}

pub(super) fn set(db: &Transaction, queue: QueueId, place: Place) -> Result<()> {
    let sql = "UPDATE mailboxes SET place = ?2 WHERE queue = ?1";
    match db
        .sql
        .execute(sql, params![queue.to_bytes(), place.number()])?
    {
        0 => Err(Error::UnknownConversation),
        _ => Ok(()),
    }
}

/// Something has been written in a chat. Whoever writes there wants to find it again, even if
/// it is muted. Every device does it by itself.
pub(super) fn bring_back(db: &Transaction, chat: &ConversationId, ours: bool) -> Result<()> {
    let sql = "UPDATE mailboxes SET place = 0 WHERE place = 2 AND muted <= ?2
               AND queue = (SELECT mailbox FROM conversations WHERE id = ?1)";
    let muted = if ours { LATEST } else { now() };
    db.sql.execute(sql, params![chat.as_bytes(), muted])?;
    Ok(())
}
