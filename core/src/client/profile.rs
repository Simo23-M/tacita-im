//! How this device's owner presents themselves. See ADR 0036.
//!
//! There is one profile, a name and a picture, and every chat begins with it. In each chat
//! the name can be another, or none: then the picture stays away too, because it would tell
//! who is behind that name. So nobody sees the picture of a profile without a name.

use rusqlite::{OptionalExtension as _, params};

use super::groups::Membership;
use super::{Client, Event, Told, conversation_on, devices, enqueue, queue_of, receipts};
use crate::address::QueueId;
use crate::content::{Content, MAX_PICTURE, clean_name};
use crate::device::{ConversationId, Device};
use crate::hash::sha256;
use crate::store::Transaction;
use crate::sync::Sync;
use crate::{Error, Result};

#[derive(Clone, PartialEq, Eq)]
pub struct Profile {
    /// May be empty.
    pub name: String,
    /// May be empty.
    pub picture: Vec<u8>,
    /// Whether to tell the others that their messages have arrived.
    pub receipts: bool,
}

/// Says which picture it is, without the picture.
pub type PictureTag = [u8; 8];

impl Profile {
    /// What goes with a name that the other side sees. Empty for nothing.
    fn picture_for(&self, name: &str) -> &[u8] {
        if name.is_empty() || name != self.name {
            return &[];
        }
        &self.picture
    }
}

/// The name of someone who has just come back, with no chats to tell.
pub(super) fn restore_name(db: &Transaction, name: &str) -> Result<()> {
    if !name.is_empty() {
        let sql = "UPDATE profile SET name = ?1";
        db.sql.execute(sql, [clean_name(name)])?;
    }
    Ok(())
}

impl Client {
    pub fn profile(&mut self) -> Result<Profile> {
        self.store.transaction(load)
    }

    /// Changes the name, also in the chats that had the one of before.
    pub fn set_profile_name(&mut self, name: &str) -> Result<()> {
        self.store.transaction(|db| {
            let name = clean_name(name);
            if load(db)?.name == name {
                return Ok(());
            }
            change_name(db, &name, Told::NotYet)?;
            devices::share_profile(db)
        })
    }

    /// Changes the picture, a JPEG, or removes it if it is empty.
    pub fn set_profile_picture(&mut self, picture: &[u8]) -> Result<()> {
        if picture.len() > MAX_PICTURE {
            return Err(Error::TooLong);
        }
        self.store.transaction(|db| {
            let profile = load(db)?;
            if profile.picture == picture {
                return Ok(());
            }
            db.sql
                .execute("UPDATE profile SET picture = ?1", [picture])?;
            devices::share_profile(db)?;
            if profile.name.is_empty() {
                return Ok(());
            }
            let sql = "SELECT id FROM conversations JOIN mailboxes ON mailbox = queue
                       WHERE own_name = ?1 AND id IN (SELECT id FROM writable)";
            let ids: Vec<Vec<u8>> = db
                .sql
                .prepare(sql)?
                .query_map([&profile.name], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for id in ids {
                let content = Content::Picture(picture.to_vec());
                enqueue(db, &ConversationId::from_bytes(id), &content)?;
            }
            Ok(())
        })
    }

    /// Chooses whether to tell the others that their messages have arrived.
    pub fn set_receipts(&mut self, on: bool) -> Result<()> {
        self.store.transaction(|db| {
            receipts::set_on(db, on)?;
            devices::share_profile(db)
        })
    }

    /// Chooses how the other side sees this device's owner. It is sent encrypted, now or
    /// as soon as the other side can be written to.
    pub fn introduce(&mut self, queue: QueueId, name: &str) -> Result<()> {
        self.store.transaction(|db| {
            let name = clean_name(name);
            let before = own_name(db, queue)?;
            if before == name {
                return Ok(());
            }
            let profile = load(db)?;
            let names = ((&profile, before.as_str()), (&profile, name.as_str()));
            rename(db, queue, names.0, names.1, Told::NotYet)?;
            adopt(db, &name)?;
            match conversation_on(db, queue)? {
                Some(chat) => devices::tell(db, &Sync::OwnName(chat, name)),
                None => Ok(()),
            }
        })
    }

    /// The picture of the other side of a chat, a JPEG from them, if there is one.
    pub fn picture(&mut self, conversation: &ConversationId) -> Result<Option<Vec<u8>>> {
        self.store.transaction(|db| picture(db, conversation))
    }
}

pub(super) fn picture(db: &Transaction, conversation: &ConversationId) -> Result<Option<Vec<u8>>> {
    let sql = "SELECT data FROM pictures WHERE conversation = ?1";
    let data = db
        .sql
        .query_row(sql, [conversation.as_bytes()], |row| row.get(0));
    Ok(data.optional()?)
}

/// Changes the name of the profile, and in the chats that had the one of before.
fn change_name(db: &Transaction, name: &str, told: Told) -> Result<()> {
    let before = load(db)?;
    // Not where there are strangers too, and no name was given.
    let sql = "SELECT queue FROM mailboxes WHERE own_name = ?1 AND restored IS NULL
               AND queue NOT IN (SELECT mailbox FROM inner_mailboxes)
               AND (own_name != ''
                    OR queue NOT IN (SELECT mailbox FROM groups WHERE kind = 0))
               ORDER BY rowid";
    let queues: Vec<_> = db
        .sql
        .prepare(sql)?
        .query_map([&before.name], |row| row.get(0).map(QueueId::from_bytes))?
        .collect::<rusqlite::Result<_>>()?;
    db.sql.execute("UPDATE profile SET name = ?1", [name])?;
    let profile = load(db)?;
    for queue in queues {
        rename(db, queue, (&before, &before.name), (&profile, name), told)?;
    }
    Ok(())
}

/// Takes the profile that another device of this person has. That one tells the contacts,
/// but in groups each device says its own name.
pub(super) fn adopt_all(db: &Transaction, name: &str, picture: &[u8], on: bool) -> Result<()> {
    if picture.len() > MAX_PICTURE {
        return Err(Error::Rejected);
    }
    let name = clean_name(name);
    if load(db)?.name != name {
        change_name(db, &name, Told::Already)?;
    }
    db.sql
        .execute("UPDATE profile SET picture = ?1", [picture])?;
    receipts::set_on(db, on)
}

/// The same for the name in one chat.
pub(super) fn adopt_own_name(db: &Transaction, queue: QueueId, name: &str) -> Result<()> {
    let (before, profile) = (own_name(db, queue)?, load(db)?);
    let name = clean_name(name);
    let (old, new) = ((&profile, before.as_str()), (&profile, name.as_str()));
    rename(db, queue, old, new, Told::Already)
}

pub(super) fn load(db: &Transaction) -> Result<Profile> {
    let sql = "SELECT name, picture, receipts FROM profile";
    Ok(db.sql.query_row(sql, [], |row| {
        Ok(Profile {
            name: row.get(0)?,
            picture: row.get(1)?,
            receipts: row.get(2)?,
        })
    })?)
}

/// The first name that someone uses becomes that of the profile, to propose it again.
pub(super) fn adopt(db: &Transaction, name: &str) -> Result<()> {
    let sql = "UPDATE profile SET name = ?1 WHERE name = '' AND ?1 != ''";
    match db.sql.execute(sql, [name])? {
        0 => Ok(()),
        _ => devices::share_profile(db),
    }
}

/// The other side can now be written to: tells what this device's owner has chosen.
pub(super) fn present(db: &Transaction, conversation: &ConversationId) -> Result<bool> {
    let (name, profile) = (own_name(db, queue_of(db, conversation)?)?, load(db)?);
    let picture = profile.picture_for(&name).to_vec();
    let said = !name.is_empty() || !picture.is_empty();
    if !name.is_empty() {
        enqueue(db, conversation, &Content::Name(name))?;
    }
    if !picture.is_empty() {
        enqueue(db, conversation, &Content::Picture(picture))?;
    }
    Ok(said)
}

/// The other side has another picture, or none if it is empty.
pub(super) fn pictured(
    db: &Transaction,
    conversation: &ConversationId,
    picture: &[u8],
) -> Result<Event> {
    if picture.len() > MAX_PICTURE {
        return Ok(Event::Refused(Error::Rejected));
    }
    if picture.is_empty() {
        forget(db, conversation)?;
    } else {
        let hash = sha256(picture)?;
        let tag: PictureTag = *hash.first_chunk().expect("a hash is longer");
        let sql = "INSERT OR REPLACE INTO pictures (conversation, tag, data) VALUES (?1, ?2, ?3)";
        db.sql
            .execute(sql, params![conversation.as_bytes(), tag, picture])?;
    }
    Ok(Event::Named(conversation.clone()))
}

pub(super) fn forget(db: &Transaction, conversation: &ConversationId) -> Result<()> {
    let sql = "DELETE FROM pictures WHERE conversation = ?1";
    db.sql.execute(sql, [conversation.as_bytes()])?;
    Ok(())
}

fn own_name(db: &Transaction, queue: QueueId) -> Result<String> {
    let sql = "SELECT own_name FROM mailboxes WHERE queue = ?1";
    let name = db.sql.query_row(sql, [queue.to_bytes()], |row| row.get(0));
    name.optional()?.ok_or(Error::UnknownConversation)
}

/// Changes the name in a chat, and the picture if another now goes with it.
fn rename(
    db: &Transaction,
    queue: QueueId,
    (old_profile, old_name): (&Profile, &str),
    (profile, name): (&Profile, &str),
    told: Told,
) -> Result<()> {
    let sql = "UPDATE mailboxes SET own_name = ?2 WHERE queue = ?1";
    db.sql.execute(sql, params![queue.to_bytes(), name])?;
    tell(db, queue, &Content::Name(name.to_owned()), told)?;
    let picture = profile.picture_for(name);
    if picture == old_profile.picture_for(old_name) {
        return Ok(());
    }
    tell(db, queue, &Content::Picture(picture.to_vec()), told)
}

/// Tells the other side of a chat, if there is one already. In a group only names count,
/// and they are part of what the members agree on.
fn tell(db: &Transaction, queue: QueueId, content: &Content, told: Told) -> Result<()> {
    let Some(id) = conversation_on(db, queue)? else {
        return Ok(());
    };
    let sent = match (Membership::find(db, &id)?, content) {
        (Some(group), Content::Name(name)) => group.introduce(db, &Device::open(db)?, name),
        (Some(_), _) => Ok(()),
        (None, _) if told == Told::Already => Ok(()),
        (None, content) => enqueue(db, &id, content).map(drop),
    };
    match sent {
        // It leaves on connecting, or it no longer matters.
        Err(Error::NotConnected | Error::Closed) => Ok(()),
        result => result,
    }
}
