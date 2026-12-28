//! Calls between two people: who can make one, and what remains of it. See ADR 0028.
//!
//! The call itself needs the network, so it is not here.

use rusqlite::params;

use super::groups::Membership;
use super::{Author, Client, Event, company, destination, enqueue, record};
use crate::address::RelayAddress;
use crate::call::CallSecret;
use crate::content::{CallOutcome, Content};
use crate::device::ConversationId;
use crate::mailbox::Mailbox;
use crate::store::Transaction;
use crate::{Error, Result};

/// A call that the other side has started.
#[derive(Clone, PartialEq, Eq)]
pub struct IncomingCall {
    /// Its number in the history, for [`Client::call_ended`].
    pub record: i64,
    /// Where the room is.
    pub relay: RelayAddress,
    pub secret: CallSecret,
}

impl Client {
    /// Where the room of a call must be. Fails if this chat cannot have calls.
    pub fn call_relay(&mut self, conversation: &ConversationId) -> Result<RelayAddress> {
        self.store.transaction(|db| {
            if !may_call(db, conversation)? {
                return Err(Error::NoCalls);
            }
            let peer = destination(db, conversation)?;
            Ok(peer.address().relay().clone())
        })
    }

    /// Tells the other side that this device is calling. Be in the room first, or they will
    /// find nobody. Returns the call's number in the history, where it is unanswered until
    /// [`Client::call_ended`].
    pub fn start_call(
        &mut self,
        conversation: &ConversationId,
        secret: &CallSecret,
    ) -> Result<i64> {
        self.store.transaction(|db| {
            if !may_call(db, conversation)? {
                return Err(Error::NoCalls);
            }
            enqueue(db, conversation, &Content::Call(secret.clone()))?;
            let message = add_record(db, conversation, Author::Me)?;
            set_outcome(db, message, CallOutcome::Unanswered, true)?;
            Ok(message)
        })
    }

    /// Notes how a call went. Has no effect if its chat has been deleted.
    pub fn call_ended(&mut self, record: i64, outcome: CallOutcome) -> Result<()> {
        self.store.transaction(|db| {
            // Someone who did not answer should find out, as with a message.
            let sql = "SELECT count(*) FROM messages WHERE number = ?1 AND NOT outgoing";
            let received: bool = db.sql.query_row(sql, [record], |row| row.get(0))?;
            let missed = received && outcome == CallOutcome::Unanswered;
            set_outcome(db, record, outcome, !missed)
        })
    }

    /// Removes a call from the history, because another one took its place: both sides
    /// called at the same time.
    pub fn forget_call(&mut self, record: i64) -> Result<()> {
        self.store.transaction(|db| {
            db.sql
                .execute("DELETE FROM messages WHERE number = ?1", [record])?;
            Ok(())
        })
    }
}

/// The other side is calling.
pub(super) fn arrived(
    db: &Transaction,
    mailbox: &Mailbox,
    conversation: &ConversationId,
    secret: CallSecret,
) -> Result<Event> {
    if !may_call(db, conversation)? {
        return Ok(Event::Refused(Error::NoCalls));
    }
    let call = IncomingCall {
        record: add_record(db, conversation, Author::Peer)?,
        relay: mailbox.address().relay().clone(),
        secret,
    };
    Ok(Event::Call(conversation.clone(), call))
}

/// Whether it is a chat between two people. Companies write only to those who write to
/// them, and a call insists more than a message.
fn may_call(db: &Transaction, conversation: &ConversationId) -> Result<bool> {
    let ours = company::left_to_us(db, conversation)?.is_some();
    let company = ours || company::is_theirs(db, conversation)?;
    Ok(!company && Membership::find(db, conversation)?.is_none())
}

fn add_record(db: &Transaction, conversation: &ConversationId, author: Author) -> Result<i64> {
    let content = Content::CallRecord(CallOutcome::Unanswered);
    record(db, conversation, author, &content)
}

/// `note` if nobody needs to look at it.
fn set_outcome(db: &Transaction, record: i64, outcome: CallOutcome, note: bool) -> Result<()> {
    let sql = "UPDATE messages SET content = ?2, note = ?3 WHERE number = ?1";
    let content = Content::CallRecord(outcome).encode();
    db.sql.execute(sql, params![record, content, note])?;
    Ok(())
}
