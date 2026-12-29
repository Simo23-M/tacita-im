//! Knowing who is on the other side, and shutting them out. See ADR 0023.

use rusqlite::{OptionalExtension as _, params};

use super::{Client, Told, circles, conversation_on, devices, farewell, queue_of};
use crate::address::QueueId;
use crate::device::{ConversationId, Device, Identity};
use crate::mailbox::Mailbox;
use crate::store::Transaction;
use crate::sync::Sync;
use crate::{Error, Result, hex};

/// What a code for comparing identities starts with.
const PREFIX: &str = "tacita-check:";

impl Client {
    /// Notes that this device's owner has compared the codes with the other person, or
    /// that they are no longer sure. It counts for the identity, so also in groups.
    pub fn set_verified(&mut self, conversation: &ConversationId, verified: bool) -> Result<()> {
        self.store.transaction(|db| {
            let peer = circles::peer(db, conversation)?;
            set_verified(db, &peer, verified)
        })
    }

    /// A text to show as a QR code to the other person, who passes it to
    /// [`Client::compare`]. It holds no secrets.
    pub fn comparison(&mut self, conversation: &ConversationId) -> Result<String> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            Ok(write_comparison(
                &device.person(),
                &circles::peer(db, conversation)?,
            ))
        })
    }

    /// Compares what the other device shows with what this one knows. If they agree the
    /// other person is verified. If not (`false`) either it is the code of another chat,
    /// or someone is between the two. Fails with [`Error::Malformed`] if it is some other
    /// text.
    pub fn compare(&mut self, conversation: &ConversationId, text: &str) -> Result<bool> {
        let shown = read_comparison(text).ok_or(Error::Malformed)?;
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            let peer = circles::peer(db, conversation)?;
            let same = shown == (peer.clone(), device.person());
            if same {
                set_verified(db, &peer, true)?;
            }
            Ok(same)
        })
    }

    /// Closes a chat between two people for good, but keeps its messages. The other side
    /// is told that it is closed, and has no way left to write here: only a new invite
    /// can start again. Like [`Client::delete_chat`], it leaves a queue to delete.
    pub fn block(&mut self, queue: QueueId) -> Result<()> {
        self.store.transaction(|db| {
            let chat = conversation_on(db, queue)?.ok_or(Error::UnknownConversation)?;
            // Groups have no other side.
            circles::peer(db, &chat)?;
            shut(db, &chat, Told::NotYet)?;
            devices::tell(db, &Sync::Blocked(chat))
        })
    }
}

/// Closes a chat, and stops receiving in its mailboxes.
pub(super) fn shut(db: &Transaction, chat: &ConversationId, told: Told) -> Result<()> {
    farewell(db, &Device::open(db)?, chat, told)?;
    let sql = "UPDATE conversations SET closed = 1 WHERE id = ?1";
    db.sql.execute(sql, [chat.as_bytes()])?;
    let sql = "SELECT mailbox FROM groups WHERE contact = ?1";
    let circle = db
        .sql
        .query_row(sql, [chat.as_bytes()], |row| row.get(0))
        .optional()?;
    if let Some(queue) = circle {
        Mailbox::block(db, QueueId::from_bytes(queue))?;
    }
    Mailbox::block(db, queue_of(db, chat)?)
}

/// Deletes what is known about someone with whom there are no more chats.
pub(super) fn forget(db: &Transaction, identity: &Identity) -> Result<()> {
    let sql = "DELETE FROM verified WHERE identity = ?1
               AND identity NOT IN (SELECT peer_identity FROM conversations
                                    WHERE peer_identity IS NOT NULL)";
    db.sql.execute(sql, [identity.as_bytes()])?;
    Ok(())
}

fn set_verified(db: &Transaction, identity: &Identity, verified: bool) -> Result<()> {
    note_verified(db, identity, verified)?;
    devices::tell(db, &Sync::Verified(identity.clone(), verified))
}

/// The same when another device of this person says it.
pub(super) fn note_verified(db: &Transaction, identity: &Identity, verified: bool) -> Result<()> {
    let sql = match verified {
        true => "INSERT OR IGNORE INTO verified (identity) VALUES (?1)",
        false => "DELETE FROM verified WHERE identity = ?1",
    };
    db.sql.execute(sql, params![identity.as_bytes()])?;
    Ok(())
}

/// Both identities, so that each side also learns whether the other has the right one
/// for it.
fn write_comparison(own: &Identity, peer: &Identity) -> String {
    let [own, peer] = [own, peer].map(|identity| hex::text(identity.as_bytes()));
    format!("{PREFIX}{own}:{peer}")
}

fn read_comparison(text: &str) -> Option<(Identity, Identity)> {
    let (own, peer) = text.strip_prefix(PREFIX)?.split_once(':')?;
    let read = |digits| Some(Identity::from_bytes(&hex::read(digits)?));
    Some((read(own)?, read(peer)?))
}
