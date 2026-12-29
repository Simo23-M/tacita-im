//! The chats of two people who have several devices. See ADR 0039.
//!
//! A chat begins between two devices. When either person has more, it goes on in a group
//! with all the devices of both, its *circle*. The device with which the chat began creates
//! the circle and offers it to the other side; once both people are in, everything goes
//! there. On the screen nothing changes: the messages belong to the same chat.
//!
//! Each person brings in their own devices, and nobody else can.

use rusqlite::{OptionalExtension as _, params};

use super::groups::{Kind, Membership, let_in, new_mailbox};
use super::{devices, drafts, enqueue_pair, now, relay_of};
use crate::address::{QueueId, RelayAddress};
use crate::content::Content;
use crate::device::groups::Roster;
use crate::device::{ConversationId, Device, Identity};
use crate::mailbox::Mailbox;
use crate::store::Transaction;
use crate::{Error, Result};

/// How often to ask again someone whose app was too old to answer, in seconds.
const ASK_AGAIN: u64 = 24 * 60 * 60;

/// The circle of a chat, if it is already the way to write to the other side.
pub(super) fn ready(db: &Transaction, chat: &ConversationId) -> Result<Option<Membership>> {
    let sql = "SELECT id FROM groups WHERE contact = ?1 AND ready";
    let id = db
        .sql
        .query_row(sql, [chat.as_bytes()], |row| row.get(0))
        .optional()?;
    match id.map(ConversationId::from_bytes) {
        Some(id) => Membership::with_id(db, &id),
        None => Ok(None),
    }
}

/// The circle of a chat, ready or not, even if this device is not in it yet.
pub(super) fn id(db: &Transaction, chat: &ConversationId) -> Result<Option<ConversationId>> {
    let sql = "SELECT id FROM groups WHERE contact = ?1";
    let id = db.sql.query_row(sql, [chat.as_bytes()], |row| row.get(0));
    Ok(id.optional()?.map(ConversationId::from_bytes))
}

/// The other side can now be written to, or this person has one device more.
pub(super) fn start(db: &Transaction, device: &Device, chat: &ConversationId) -> Result<()> {
    if !devices::has_others(db, device)? {
        return Ok(());
    }
    // Whoever does not have the chat between two devices cannot offer anything.
    if id(db, chat)?.is_none() && has_pair(db, chat)? {
        let relay = relay_of(db, chat)?;
        let (mailbox, card) = new_mailbox(db, device, &relay, "")?;
        let circle = device.create_pair(&card)?;
        let sql =
            "INSERT INTO groups (id, mailbox, name, kind, contact) VALUES (?1, ?2, '', ?3, ?4)";
        db.sql.execute(
            sql,
            params![
                circle.as_bytes(),
                mailbox.address().queue().to_bytes(),
                Kind::Pair.number(),
                chat.as_bytes()
            ],
        )?;
        offer(db, chat, &circle)?;
    }
    devices::share_chat(db, device, chat)
}

/// Whether this device has the chat between two devices, and can write there.
fn has_pair(db: &Transaction, chat: &ConversationId) -> Result<bool> {
    let sql = "SELECT peer IS NOT NULL AND NOT closed FROM conversations WHERE id = ?1";
    Ok(db.sql.query_row(sql, [chat.as_bytes()], |row| row.get(0))?)
}

fn offer(db: &Transaction, chat: &ConversationId, circle: &ConversationId) -> Result<()> {
    enqueue_pair(db, chat, &Content::Circle(circle.clone()))?;
    let sql = "UPDATE groups SET offered = ?2 WHERE id = ?1";
    db.sql.execute(sql, params![circle.as_bytes(), now()])?;
    Ok(())
}

/// Asks again whoever has not answered: they may have a newer app by now.
pub(super) fn offer_again(db: &Transaction) -> Result<()> {
    let sql =
        "SELECT contact, groups.id FROM groups JOIN conversations ON contact = conversations.id
               WHERE kind = 1 AND NOT ready AND inviter IS NULL AND offered BETWEEN 1 AND ?1
                     AND peer IS NOT NULL AND NOT closed";
    let limit = now().saturating_sub(ASK_AGAIN);
    let due = db
        .sql
        .prepare(sql)?
        .query_map([limit], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (chat, circle) in due {
        let (chat, circle) = (
            ConversationId::from_bytes(chat),
            ConversationId::from_bytes(circle),
        );
        offer(db, &chat, &circle)?;
    }
    Ok(())
}

/// The other side offers a circle for this chat.
pub(super) fn offered(
    db: &Transaction,
    device: &Device,
    chat: &ConversationId,
    circle: &ConversationId,
) -> Result<()> {
    if ready(db, chat)?.is_some() || id(db, chat)?.as_ref() == Some(circle) {
        return Ok(());
    }
    if id(db, chat)?.is_some() {
        // Both have offered one at the same time. Both must choose the same, without asking.
        if device.person().as_bytes() < peer(db, chat)?.as_bytes() {
            return Ok(());
        }
        forget(db, device, chat)?;
    }
    let inviter = peer(db, chat)?;
    let relay = relay_of(db, chat)?;
    let key_package = wait(db, device, chat, circle, &relay, &inviter)?;
    enqueue_pair(db, chat, &Content::CircleJoin(circle.clone(), key_package))?;
    devices::share_chat(db, device, chat)
}

/// Prepares to be let into a circle by `inviter`, and returns the key package for them.
pub(super) fn wait(
    db: &Transaction,
    device: &Device,
    chat: &ConversationId,
    circle: &ConversationId,
    relay: &RelayAddress,
    inviter: &Identity,
) -> Result<Vec<u8>> {
    let (mailbox, card) = new_mailbox(db, device, relay, "")?;
    let_in(
        db,
        device,
        circle,
        (&mailbox, &card),
        inviter,
        Kind::Pair,
        Some(chat),
    )
}

/// The other side accepts the circle offered from here. Returns whether it is them.
pub(super) fn accepted(
    db: &Transaction,
    device: &Device,
    chat: &ConversationId,
    circle: &ConversationId,
    key_package: Vec<u8>,
) -> Result<bool> {
    if id(db, chat)?.as_ref() != Some(circle) {
        // It lost against the one of the other side.
        return Ok(true);
    }
    let Some(group) = Membership::with_id(db, circle)? else {
        return Ok(false);
    };
    if device.read_group_key_package(&key_package)?.person() != &peer(db, chat)? {
        return Ok(false);
    }
    group.add(db, device, key_package)?;
    Ok(true)
}

/// Checks a circle that this device has just entered.
pub(super) fn check(
    db: &Transaction,
    device: &Device,
    chat: &ConversationId,
    roster: &Roster,
) -> Result<()> {
    let (me, them) = (device.person(), peer(db, chat)?);
    let people = roster.people();
    if !roster.rules.pair
        || !people
            .iter()
            .all(|&person| *person == me || *person == them)
    {
        return Err(Error::Rejected);
    }
    Ok(())
}

/// If both people are in the circle, from now on everything goes there.
pub(super) fn settle(
    db: &Transaction,
    device: &Device,
    circle: &ConversationId,
    chat: &ConversationId,
    roster: &Roster,
) -> Result<()> {
    if !roster.has(&peer(db, chat)?) || !device.is_member(circle)? {
        return Ok(());
    }
    let sql = "UPDATE groups SET ready = 1 WHERE id = ?1 AND NOT ready";
    if db.sql.execute(sql, [circle.as_bytes()])? > 0 {
        drafts::leave(db, chat)?;
    }
    Ok(())
}

/// Deletes the circle of a chat, with its keys and its mailbox unless it is the chat's.
pub(super) fn forget(db: &Transaction, device: &Device, chat: &ConversationId) -> Result<()> {
    let Some(circle) = id(db, chat)? else {
        return Ok(());
    };
    let sql = "SELECT groups.mailbox FROM groups WHERE id = ?1
               AND mailbox NOT IN (SELECT mailbox FROM conversations)";
    let inner = db
        .sql
        .query_row(sql, [circle.as_bytes()], |row| row.get(0))
        .optional()?;
    super::groups::forget_all(db, device, &circle)?;
    if let Some(queue) = inner {
        let queue = QueueId::from_bytes(queue);
        Mailbox::load(db, queue)?
            .ok_or(Error::Damaged)?
            .retire(db)?;
    }
    Ok(())
}

/// Who is on the other side: the identity of their first device.
pub(super) fn peer(db: &Transaction, chat: &ConversationId) -> Result<Identity> {
    let sql = "SELECT peer_identity FROM conversations WHERE id = ?1";
    let peer: Option<Vec<u8>> = db
        .sql
        .query_row(sql, [chat.as_bytes()], |row| row.get(0))
        .optional()?
        .ok_or(Error::UnknownConversation)?;
    // Groups have none.
    let peer = peer.ok_or(Error::UnknownConversation)?;
    Ok(Identity::from_bytes(&peer))
}

/// Whether the other end of the chat between two devices may still write there. Once there
/// is a circle, a device that its owner has removed from it may not.
pub(super) fn may_use_pair(
    db: &Transaction,
    device: &Device,
    chat: &ConversationId,
) -> Result<bool> {
    let Some(circle) = ready(db, chat)? else {
        return Ok(true);
    };
    let roster = device.roster(&circle.id)?;
    Ok(roster.member(&device.peer(chat)?).is_some())
}
