//! Calls: who can make one, and what remains of it. See ADR 0028 and, for groups, 0031.
//!
//! The call itself needs the network, so it is not here.

use rusqlite::{OptionalExtension as _, params};

use super::groups::Membership;
use super::{
    Author, Client, Event, Origin, check_writable, circles, company, devices, enqueue, record,
    relay_of, set_id,
};
use crate::address::RelayAddress;
use crate::call::{CallSecret, RoomId};
use crate::content::{CallOutcome, Content, GROUP_CALL_RECORD, MessageId, PastGroupCall};
use crate::device::{ConversationId, Device};
use crate::group_call::{GroupCipher, GroupKey};
use crate::store::Transaction;
use crate::sync::Sync;
use crate::{Error, Result};

/// A call that the other side has started.
#[derive(Clone, PartialEq, Eq)]
pub struct IncomingCall {
    /// Its number in the history, for [`Client::call_ended`].
    pub record: i64,
    /// Where the room is.
    pub relay: RelayAddress,
    /// What this device needs to answer.
    pub secret: CallSecret,
    /// The same for all the devices of the two sides, and only a name.
    pub call: RoomId,
}

/// A call in a group that may still be going on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OpenCall {
    /// Its number in the history.
    pub record: i64,
    pub room: RoomId,
}

/// How many calls of a group to look at. There is one at a time, unless two members have
/// started theirs at the same moment.
const MOST_OPEN: u32 = 4;

impl Client {
    /// Where the calls of a group are.
    pub fn group_relay(&mut self, group: &ConversationId) -> Result<RelayAddress> {
        self.store
            .transaction(|db| Ok(member(db, group)?.0.relay().clone()))
    }

    /// What this device needs to enter a call of a group. Fails if it is not a member.
    pub fn enter_group_call(
        &mut self,
        group: &ConversationId,
        room: RoomId,
    ) -> Result<(RelayAddress, GroupCipher)> {
        self.store.transaction(|db| {
            let (membership, device) = member(db, group)?;
            let key = device.call_key(group, room)?;
            let cipher = GroupCipher::new(&device, group, room, key)?;
            Ok((membership.relay().clone(), cipher))
        })
    }

    /// What protects the call since the last change of the group. Fails with
    /// [`Error::Closed`] once this device is no longer a member.
    pub fn group_call_key(&mut self, group: &ConversationId, room: RoomId) -> Result<GroupKey> {
        self.store.transaction(|db| {
            let (_, device) = member(db, group)?;
            device.call_key(group, room)
        })
    }

    /// Tells the other members that they can enter the room. Be there first. Returns the
    /// call's number in the history.
    pub fn start_group_call(&mut self, group: &ConversationId, room: RoomId) -> Result<i64> {
        self.store.transaction(|db| {
            let (membership, device) = member(db, group)?;
            let id = membership
                .broadcast(db, &device, &Content::GroupCall(room))?
                .id;
            let record = opened(db, group, Author::Me, room)?.record;
            set_id(db, record, id)?;
            Ok(record)
        })
    }

    /// Which of the last calls of a group may still be going on, from the newest.
    pub fn open_group_calls(&mut self, group: &ConversationId) -> Result<Vec<OpenCall>> {
        self.store.transaction(|db| {
            let sql = "SELECT number, content FROM messages
                       WHERE conversation = ?1 AND substr(content, 1, 1) = ?2
                       ORDER BY number DESC LIMIT ?3";
            let kind = [GROUP_CALL_RECORD];
            let mut calls = Vec::new();
            let mut found = db.sql.prepare(sql)?;
            let mut rows = found.query(params![group.as_bytes(), kind, MOST_OPEN])?;
            while let Some(row) = rows.next()? {
                let call = Content::decode(&row.get::<_, Vec<u8>>(1)?);
                if let Ok(Content::GroupCallRecord(PastGroupCall {
                    room, over: false, ..
                })) = call
                {
                    let record = row.get(0)?;
                    calls.push(OpenCall { record, room });
                }
            }
            Ok(calls)
        })
    }

    /// Notes that this device has taken part for this long, besides any other time.
    pub fn left_group_call(&mut self, record: i64, talked: u32) -> Result<()> {
        self.change_group_call(record, |call| {
            call.talked = call.talked.saturating_add(talked);
        })
    }

    /// Notes that nobody is there any more.
    pub fn group_call_over(&mut self, record: i64) -> Result<()> {
        self.change_group_call(record, |call| call.over = true)
    }

    /// Has no effect if the chat has been deleted.
    fn change_group_call(
        &mut self,
        record: i64,
        change: impl FnOnce(&mut PastGroupCall),
    ) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "SELECT content FROM messages WHERE number = ?1";
            let row = |row: &rusqlite::Row| row.get::<_, Vec<u8>>(0);
            let Some(content) = db.sql.query_row(sql, [record], row).optional()? else {
                return Ok(());
            };
            let Content::GroupCallRecord(mut call) = Content::decode(&content)? else {
                return Err(Error::Damaged);
            };
            change(&mut call);
            // Whoever did not take part should find out, as with a message.
            db.sql.execute(
                "UPDATE messages SET content = ?2, note = note OR ?3 WHERE number = ?1",
                params![
                    record,
                    Content::GroupCallRecord(call).encode(),
                    call.talked > 0
                ],
            )?;
            Ok(())
        })
    }

    /// Where the room of a call must be. Fails if this chat cannot have calls.
    pub fn call_relay(&mut self, conversation: &ConversationId) -> Result<RelayAddress> {
        self.store.transaction(|db| {
            if !may_call(db, conversation)? {
                return Err(Error::NoCalls);
            }
            check_writable(db, conversation)?;
            relay_of(db, conversation)
        })
    }

    /// What to call each device of the other side with.
    pub fn call_secrets(
        &mut self,
        conversation: &ConversationId,
        secret: &CallSecret,
    ) -> Result<Vec<CallSecret>> {
        self.store.transaction(|db| {
            let Some(circle) = circles::ready(db, conversation)? else {
                return Ok(vec![secret.clone()]);
            };
            let peer = circles::peer(db, conversation)?;
            let roster = Device::open(db)?.roster(&circle.id)?;
            let theirs = roster.members.iter().filter(|it| *it.person() == peer);
            theirs
                .map(|device| secret.for_device(&device.identity))
                .collect()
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
            let id = enqueue(db, conversation, &Content::Call(secret.clone()))?.id;
            add_record(db, conversation, Author::Me, id)
        })
    }

    /// Notes how a call went. Has no effect if its chat has been deleted.
    pub fn call_ended(&mut self, record: i64, outcome: CallOutcome) -> Result<()> {
        self.store.transaction(|db| {
            went(db, record, outcome)?;
            // Every device finds out by itself that nobody has answered.
            if outcome == CallOutcome::Unanswered {
                return Ok(());
            }
            match name_of(db, record)? {
                Some((chat, id)) => devices::tell(db, &Sync::Called(chat, id, outcome)),
                None => Ok(()),
            }
        })
    }

    /// Tells the other devices of this person that they can stop ringing, because this one
    /// has answered.
    pub fn call_answered(&mut self, record: i64) -> Result<()> {
        self.store.transaction(|db| match name_of(db, record)? {
            Some((chat, id)) => devices::tell(db, &Sync::Answered(chat, id)),
            None => Ok(()),
        })
    }

    /// Removes a call from the history, because another one took its place: both sides
    /// called at the same time.
    pub fn forget_call(&mut self, record: i64) -> Result<()> {
        self.store.transaction(|db| {
            if let Some((chat, id)) = name_of(db, record)? {
                devices::tell(db, &Sync::Dropped(chat, id))?;
            }
            drop_record(db, record)
        })
    }
}

/// The group, if this device is in it now.
fn member<'a>(db: &'a Transaction<'a>, group: &ConversationId) -> Result<(Membership, Device<'a>)> {
    let device = Device::open(db)?;
    let membership = Membership::find(db, group)?.ok_or(Error::NoCalls)?;
    membership.check_active(db, &device)?;
    Ok((membership, device))
}

/// Someone has started a call in a group.
pub(super) fn opened(
    db: &Transaction,
    group: &ConversationId,
    author: Author,
    room: RoomId,
) -> Result<OpenCall> {
    let call = PastGroupCall {
        room,
        over: false,
        talked: 0,
    };
    let record = record(db, group, author, &Content::GroupCallRecord(call))?;
    Ok(OpenCall { record, room })
}

/// The other side is calling.
pub(super) fn arrived(
    db: &Transaction,
    relay: &RelayAddress,
    conversation: &ConversationId,
    (origin, secret): (Origin, CallSecret),
    id: MessageId,
) -> Result<Event> {
    if !may_call(db, conversation)? {
        return Ok(Event::Refused(Error::NoCalls));
    }
    let record = add_record(db, conversation, Author::Peer, id)?;
    if devices::catch_up(db, conversation, id)? {
        return Ok(Event::Elsewhere(conversation.clone()));
    }
    let call = IncomingCall {
        record,
        relay: relay.clone(),
        call: secret.room(),
        secret: match origin {
            Origin::Circle => secret.for_device(&Device::open(db)?.identity())?,
            _ => secret,
        },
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

/// This person is calling with another device.
pub(super) fn by_us(db: &Transaction, conversation: &ConversationId, id: MessageId) -> Result<()> {
    add_record(db, conversation, Author::Me, id)?;
    devices::catch_up(db, conversation, id).map(drop)
}

pub(super) fn drop_record(db: &Transaction, record: i64) -> Result<()> {
    let sql = "DELETE FROM messages WHERE number = ?1";
    db.sql.execute(sql, [record])?;
    Ok(())
}

fn add_record(
    db: &Transaction,
    conversation: &ConversationId,
    author: Author,
    id: MessageId,
) -> Result<i64> {
    let content = Content::CallRecord(CallOutcome::Unanswered);
    let record = record(db, conversation, author, &content)?;
    set_id(db, record, id)?;
    Ok(record)
}

/// Notes how a call went, on any device of this person. One that did not take part says
/// nothing against one that did.
pub(super) fn went(db: &Transaction, record: i64, outcome: CallOutcome) -> Result<()> {
    // Whoever did not answer should find out, as with a message.
    let known = outcome != CallOutcome::Unanswered;
    if !known {
        let sql = "SELECT content FROM messages WHERE number = ?1";
        let row = |row: &rusqlite::Row| row.get::<_, Vec<u8>>(0);
        let content = db.sql.query_row(sql, [record], row).optional()?;
        let answered = content.is_some_and(|content| {
            let content = Content::decode(&content);
            !matches!(content, Ok(Content::CallRecord(CallOutcome::Unanswered)))
        });
        if answered {
            return Ok(());
        }
    }
    let content = Content::CallRecord(outcome).encode();
    let sql = "UPDATE messages SET content = ?2, note = ?3 WHERE number = ?1";
    db.sql.execute(sql, params![record, content, known])?;
    Ok(())
}

/// What the other devices call a record.
fn name_of(db: &Transaction, record: i64) -> Result<Option<(ConversationId, MessageId)>> {
    let sql = "SELECT conversation, id FROM messages WHERE number = ?1 AND id IS NOT NULL";
    let row = db.sql.query_row(sql, [record], |row| {
        let (chat, id) = (row.get(0)?, row.get(1)?);
        Ok((ConversationId::from_bytes(chat), MessageId::from_bytes(id)))
    });
    Ok(row.optional()?)
}
