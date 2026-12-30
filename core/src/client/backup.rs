//! Copying the chats to a file, and reading them again on another device. See ADR 0045.
//!
//! The copy has what can be read, and none of the keys: with those of an old copy a device
//! would break the encryption of the chats that it still has. So what comes back are chats
//! that can only be read, each beside the one that began after it. Nor does it say whose codes
//! were compared: whoever makes someone open a file could pass for anyone.

use std::io::{Read, Write};

use rusqlite::params;

use super::{Client, acts, devices, files, groups, profile, relay_of};
use crate::address::RelayAddress;
use crate::backup::{BackupKey, Opener, Sealer};
use crate::content::{Content, PastGroupCall, clean_name};
use crate::device::{ConversationId, Identity};
use crate::mailbox::Mailbox;
use crate::random::random_bytes;
use crate::store::Transaction;
use crate::sync::{PastAct, PastMessage};
use crate::wire::{Reader, Writer};
use crate::{Error, Result};

/// The kinds of record. Those of a later version are skipped. Never reuse a number.
const CHAT: u8 = 1;
/// Of the chat before it, from the last to the first.
const MESSAGE: u8 = 2;
/// A piece of the file of the message before it, in order.
const PART: u8 = 3;
/// Done with a message of the chat before it.
const ACT: u8 = 4;
/// The picture of the other side of the chat before it.
const PICTURE: u8 = 5;

/// What [`Client::restore`] has found in a copy.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Restored {
    /// Chats that have come back.
    pub chats: u32,
    /// Chats that were already here, and stay as they are.
    pub present: u32,
}

impl Client {
    /// Copies every chat, with or without their files, and returns what opens the copy: it
    /// is not kept here. Messages that disappear, photos to open once and what has not left
    /// yet are not copied.
    pub fn back_up(&mut self, out: impl Write, with_files: bool) -> Result<BackupKey> {
        let key = BackupKey::new()?;
        let mut out = Sealer::new(out, &key)?;
        self.store.transaction(|db| {
            let sql = "SELECT id FROM conversations ORDER BY rowid";
            for chat in devices::ids(db, sql)? {
                write_chat(db, &chat, &mut out, with_files)?;
            }
            Ok(())
        })?;
        out.finish()?;
        Ok(key)
    }

    /// Brings back the chats of a copy that are not here. All of them, or none.
    pub fn restore(&mut self, from: impl Read, key: &BackupKey) -> Result<Restored> {
        let mut from = Opener::new(from, key)?;
        self.store.transaction(|db| {
            let mut restored = Restored::default();
            // The chat and the message that the next records are about, if they are wanted.
            let (mut chat, mut message) = (None, None);
            while let Some((kind, data)) = from.record()? {
                match (kind, &chat) {
                    (CHAT, _) => {
                        (chat, message) = (add_chat(db, &data).map_err(damaged)?, None);
                        match chat {
                            Some(_) => restored.chats += 1,
                            None => restored.present += 1,
                        }
                    }
                    (MESSAGE, Some(chat)) => {
                        message = add_message(db, chat, &data).map_err(damaged)?;
                    }
                    (PART, Some(_)) => {
                        if let Some(message) = &mut message {
                            message.add(db, &data)?;
                        }
                    }
                    (ACT, Some(chat)) => {
                        match PastAct::read(&mut Reader(&data)) {
                            // From a later version.
                            Err(Error::Unsupported) => {}
                            Err(error) => return Err(damaged(error)),
                            Ok(act) => acts::adopt_past(db, chat, &[act]).map_err(damaged)?,
                        }
                    }
                    (PICTURE, Some(chat)) => {
                        profile::pictured(db, chat, &data).map_err(damaged)?;
                    }
                    _ => {}
                }
            }
            Ok(restored)
        })
    }
}

/// What does not make sense in a file is no fault of the database.
fn damaged(error: Error) -> Error {
    match error.blames_the_envelope() {
        true => Error::DamagedBackup,
        false => error,
    }
}

fn write_chat(
    db: &Transaction,
    chat: &ConversationId,
    out: &mut Sealer<impl Write>,
    with_files: bool,
) -> Result<()> {
    let sql = "SELECT coalesce(restored, conversations.id), groups.name, mailboxes.name,
                      own_name, coalesce(peer_name, ''), peer_identity
               FROM conversations JOIN mailboxes ON conversations.mailbox = queue
               LEFT JOIN groups ON groups.mailbox = queue AND kind IN (0, 3)
               WHERE conversations.id = ?1";
    let relay = relay_of(db, chat)?;
    let mut record = Writer::default();
    db.sql.query_row(sql, [chat.as_bytes()], |row| {
        record.bytes(&row.get::<_, Vec<u8>>(0)?);
        record.bytes(relay.to_string().as_bytes());
        let title: Option<String> = row.get(1)?;
        record.optional(title.as_ref().map(String::as_bytes));
        for column in 2..5 {
            record.bytes(row.get::<_, String>(column)?.as_bytes());
        }
        record.optional(row.get::<_, Option<Vec<u8>>>(5)?.as_deref());
        Ok(())
    })?;
    for (person, name) in groups::names(db, chat)? {
        record.bytes(person.as_bytes());
        record.bytes(name.as_bytes());
    }
    out.record(CHAT, &record.0)?;
    if let Some(picture) = profile::picture(db, chat)? {
        out.record(PICTURE, &picture)?;
    }

    let sql =
        "SELECT outgoing, sender, note, arrived, time, id, content, number, state FROM messages
               LEFT JOIN files ON message = number
               WHERE conversation = ?1 AND state IS NOT 0 AND lasting = 0
               ORDER BY number DESC";
    let mut statement = db.sql.prepare(sql)?;
    let mut rows = statement.query([chat.as_bytes()])?;
    while let Some(row) = rows.next()? {
        let mut message = PastMessage::load(row)?;
        let content = Content::decode(&message.content).map_err(|_| Error::Damaged)?;
        message.content = lifeless(content).encode();
        let mut record = Writer::default();
        message.write(&mut record);
        out.record(MESSAGE, &record.0)?;
        if with_files {
            files::each_part(db, row.get(7)?, |part| out.record(PART, part))?;
        }
    }
    acts::each_past(db, chat, false, |act| {
        let mut record = Writer::default();
        act.write(&mut record);
        out.record(ACT, &record.0)
    })
}

/// A message without what it could still do.
fn lifeless(content: Content) -> Content {
    match content {
        Content::GroupCallRecord(call) => {
            Content::GroupCallRecord(PastGroupCall { over: true, ..call })
        }
        content => content.spent().without_erase(),
    }
}

/// `None` if it is already here, as it was or from another copy.
fn add_chat(db: &Transaction, data: &[u8]) -> Result<Option<ConversationId>> {
    let mut data = Reader(data);
    let origin = data.id()?;
    let relay: RelayAddress = data.text()?.parse()?;
    let title = data.optional()?.map(<[u8]>::to_vec);
    let (name, own_name, peer_name) = (data.owned_text()?, data.owned_text()?, data.text()?);
    let peer = data.optional()?.map(Identity::from_bytes);
    if title.is_none() && peer.is_none() {
        return Err(Error::Malformed);
    }
    let sql = "SELECT EXISTS (SELECT 1 FROM conversations WHERE id = ?1)
               OR EXISTS (SELECT 1 FROM mailboxes WHERE restored = ?1)";
    if db
        .sql
        .query_row(sql, [origin.as_bytes()], |row| row.get(0))?
    {
        return Ok(None);
    }

    // With an id of its own, so that nothing can mistake it for the chat that it was.
    let chat = ConversationId::from_bytes(random_bytes::<16>()?.to_vec());
    let mailbox = Mailbox::new(&relay)?;
    mailbox.save(db)?;
    let queue = mailbox.address().queue();
    let sql = "UPDATE mailboxes SET name = ?2, own_name = ?3, restored = ?4 WHERE queue = ?1";
    let params = params![queue.to_bytes(), name, own_name, origin.as_bytes()];
    db.sql.execute(sql, params)?;
    let sql = "INSERT INTO conversations (id, mailbox, peer_identity, peer_name, began, closed)
               VALUES (?1, ?2, ?3, ?4, 0, 1)";
    let person = peer.as_ref().map(Identity::as_bytes);
    let params = params![
        chat.as_bytes(),
        queue.to_bytes(),
        person,
        clean_name(peer_name)
    ];
    db.sql.execute(sql, params)?;
    if let Some(title) = title {
        let title = String::from_utf8(title).map_err(|_| Error::Malformed)?;
        let mut people = Vec::new();
        while !data.0.is_empty() {
            people.push((data.identity()?, clean_name(data.text()?)));
        }
        groups::remember(db, &chat, queue, &clean_name(&title), &people)?;
    }
    Ok(Some(chat))
}

/// Returns the message if its file may follow.
fn add_message(
    db: &Transaction,
    chat: &ConversationId,
    data: &[u8],
) -> Result<Option<files::Restoring>> {
    let mut data = Reader(data);
    let message = PastMessage::read(&mut data)?;
    data.end()?;
    match devices::adopt_message(db, chat, message)? {
        Some((number, Some(media))) => Ok(Some(files::Restoring::new(db, number, &media)?)),
        _ => Ok(None),
    }
}
