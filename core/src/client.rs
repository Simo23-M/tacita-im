//! Everything an app needs, one method per action.
//!
//! Each action is one database transaction. This is where the rule "save together
//! what belongs together" is applied, so apps should use [`Client`] and not the
//! modules below it.

use std::time::{Duration, SystemTime};

use rusqlite::{OptionalExtension as _, params};

use crate::address::{QueueAddress, QueueId, RelayAddress};
use crate::content::{Content, clean_name};
use crate::delivery::{Envelope, EnvelopeId, Inbox, Outbox};
use crate::device::{ConversationId, Device, Identity};
use crate::invite::Invite;
use crate::mailbox::{Destination, Mailbox, RetiredQueue};
use crate::store::{Store, Transaction};
use crate::{Error, Result};

/// Longest text accepted, in bytes, so that the envelope fits the relay's limit.
const MAX_TEXT: usize = 32 * 1024;

/// What an incoming envelope caused. Like [`Content`], it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    /// The other side can now be written to. People should compare identities.
    Connected(ConversationId),
    /// Already saved in the history.
    Message(ConversationId, Content),
    /// The other side has deleted the chat. Nothing more can be sent.
    Closed(ConversationId),
    /// The other side has said how it wants to be called.
    Named(ConversationId),
    /// The envelope was invalid, or from a newer version of Tacita.
    Refused(Error),
}

/// A message in the history.
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    /// Written on this device, not received.
    pub outgoing: bool,
    /// Not yet with the relay. Only possible if `outgoing`.
    pub waiting: bool,
    /// By this device's clock.
    pub time: SystemTime,
    pub content: Content,
}

/// One entry in the list of chats. It starts as an invite that nobody has used.
#[derive(Clone, PartialEq, Eq)]
pub struct Chat {
    /// Where its messages arrive. Identifies the chat on this device.
    pub queue: QueueId,
    /// What this device's owner calls the other side, empty at first. Never sent.
    pub name: String,
    /// How this device's owner introduces themselves here, or empty.
    pub own_name: String,
    /// How the other side introduces itself, or empty. Nobody has checked it: only the
    /// identities prove who it is.
    pub peer_name: String,
    /// Missing until someone uses the invite.
    pub conversation: Option<ConversationId>,
    /// Whether [`Client::send`] works already.
    pub connected: bool,
    /// Whether the other side has deleted it.
    pub closed: bool,
    /// Messages received and not yet marked with [`Client::mark_read`].
    pub unread: u32,
    pub last: Option<Message>,
}

pub struct Client {
    store: Store,
}

impl Client {
    /// Creates the device's identity if the database is new.
    pub fn open(mut store: Store) -> Result<Self> {
        store.transaction(|db| Device::open(db).map(drop))?;
        Ok(Self { store })
    }

    pub fn identity(&mut self) -> Result<Identity> {
        self.store
            .transaction(|db| Ok(Device::open(db)?.identity()))
    }

    /// Creates an invite for one person, who will write to a new queue on `relay`.
    pub fn invite(&mut self, relay: &RelayAddress) -> Result<Invite> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            let mailbox = Mailbox::new(relay)?;
            mailbox.save(db)?;
            let invite = Invite {
                destination: mailbox.destination()?,
                identity: device.identity(),
                key_package: device.key_package()?,
            };
            db.sql.execute(
                "UPDATE mailboxes SET key_package = ?2 WHERE queue = ?1",
                params![mailbox.address().queue().to_bytes(), invite.key_package],
            )?;
            Ok(invite)
        })
    }

    /// The invites that nobody has used yet, oldest first.
    pub fn invites(&mut self) -> Result<Vec<Invite>> {
        self.store.transaction(|db| {
            let identity = Device::open(db)?.identity();
            let mut invites = Vec::new();
            for mailbox in Mailbox::load_all(db)? {
                let key_package: Option<Vec<u8>> = db.sql.query_row(
                    "SELECT key_package FROM mailboxes WHERE queue = ?1",
                    [mailbox.address().queue().to_bytes()],
                    |row| row.get(0),
                )?;
                if let Some(key_package) = key_package {
                    invites.push(Invite {
                        destination: mailbox.destination()?,
                        identity: identity.clone(),
                        key_package,
                    });
                }
            }
            Ok(invites)
        })
    }

    /// Accepts an invite, receiving on a new queue on `relay`. Queues what the
    /// other side needs to join.
    pub fn accept(&mut self, invite: &Invite, relay: &RelayAddress) -> Result<ConversationId> {
        ensure_same_relay(relay, &invite.destination)?;
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            let mailbox = Mailbox::new(relay)?;
            mailbox.save(db)?;
            let (conversation, welcome) =
                device.start_conversation(&invite.identity, &invite.key_package)?;
            Outbox::new(db).push(&invite.destination, &welcome)?;
            db.sql.execute(
                "INSERT INTO conversations (id, mailbox, peer) VALUES (?1, ?2, ?3)",
                params![
                    conversation.as_bytes(),
                    mailbox.address().queue().to_bytes(),
                    invite.destination.to_string(),
                ],
            )?;
            // Sent encrypted, so the relay cannot read it.
            let reply_to = Content::ReplyAddress(mailbox.destination()?);
            enqueue(db, &conversation, &reply_to)?;
            Ok(conversation)
        })
    }

    /// Every conversation, oldest first.
    pub fn conversations(&mut self) -> Result<Vec<ConversationId>> {
        self.store.transaction(|db| {
            db.sql
                .prepare("SELECT id FROM conversations ORDER BY rowid")?
                .query_map([], |row| row.get(0).map(ConversationId::from_bytes))?
                .map(|id| Ok(id?))
                .collect()
        })
    }

    /// Every chat, including unused invites, oldest first.
    pub fn chats(&mut self) -> Result<Vec<Chat>> {
        self.store.transaction(|db| {
            let sql = "SELECT queue, name, conversations.id, peer IS NOT NULL, coalesce(closed, 0),
                              (SELECT count(*) FROM messages WHERE number > seen
                               AND conversation = conversations.id AND NOT outgoing),
                              own_name, coalesce(peer_name, '')
                       FROM mailboxes LEFT JOIN conversations ON mailbox = queue
                       ORDER BY mailboxes.rowid";
            db.sql
                .prepare(sql)?
                .query_map([], |row| {
                    let id: Option<Vec<u8>> = row.get(2)?;
                    Ok(Chat {
                        queue: QueueId::from_bytes(row.get(0)?),
                        name: row.get(1)?,
                        conversation: id.map(ConversationId::from_bytes),
                        connected: row.get(3)?,
                        closed: row.get(4)?,
                        unread: row.get(5)?,
                        own_name: row.get(6)?,
                        peer_name: row.get(7)?,
                        last: None,
                    })
                })?
                .map(|chat| {
                    let mut chat = chat?;
                    if let Some(conversation) = &chat.conversation {
                        chat.last = read_history(db, conversation, 1)?.pop();
                    }
                    Ok(chat)
                })
                .collect()
        })
    }

    /// Notes that this device's owner has seen every message in a chat.
    pub fn mark_read(&mut self, queue: QueueId) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "UPDATE mailboxes SET seen = coalesce(
                           (SELECT max(number) FROM messages JOIN conversations
                            ON conversation = conversations.id WHERE mailbox = queue), seen)
                       WHERE queue = ?1";
            match db.sql.execute(sql, [queue.to_bytes()])? {
                0 => Err(Error::UnknownConversation),
                _ => Ok(()),
            }
        })
    }

    /// Chooses how the other side sees this device's owner. It is sent encrypted, now or
    /// as soon as the other side can be written to.
    pub fn introduce(&mut self, queue: QueueId, name: &str) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "UPDATE mailboxes SET own_name = ?2 WHERE queue = ?1 AND own_name != ?2";
            if db
                .sql
                .execute(sql, params![queue.to_bytes(), clean_name(name)])?
                == 0
            {
                // The same as before, or there is no such chat.
                return Mailbox::load(db, queue)?
                    .map(drop)
                    .ok_or(Error::UnknownConversation);
            }
            let sql = "SELECT id FROM conversations WHERE mailbox = ?1";
            let conversation: Option<Vec<u8>> = db
                .sql
                .query_row(sql, [queue.to_bytes()], |row| row.get(0))
                .optional()?;
            let Some(id) = conversation else {
                return Ok(());
            };
            match send_name(db, &ConversationId::from_bytes(id)) {
                // It leaves on connecting, or it no longer matters.
                Err(Error::NotConnected | Error::Closed) => Ok(()),
                result => result,
            }
        })
    }

    /// Changes what this device's owner calls the other side.
    pub fn rename(&mut self, queue: QueueId, name: &str) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "UPDATE mailboxes SET name = ?2 WHERE queue = ?1";
            match db.sql.execute(sql, params![queue.to_bytes(), name])? {
                0 => Err(Error::UnknownConversation),
                _ => Ok(()),
            }
        })
    }

    /// Deletes a chat, or an invite, with its messages and keys. What remains is to
    /// send a last envelope that tells the other side, and to delete the queue from
    /// the relay: see [`Client::queues_to_delete`].
    pub fn delete_chat(&mut self, queue: QueueId) -> Result<()> {
        self.store.transaction(|db| {
            let mailbox = Mailbox::load(db, queue)?.ok_or(Error::UnknownConversation)?;
            let device = Device::open(db)?;
            let sql = "SELECT key_package FROM mailboxes WHERE queue = ?1";
            let unused: Option<Vec<u8>> = db
                .sql
                .query_row(sql, [queue.to_bytes()], |row| row.get(0))?;
            if let Some(key_package) = unused {
                // Whoever still has the invite can no longer use it.
                device.delete_key_package(&key_package)?;
            }
            let sql = "SELECT id FROM conversations WHERE mailbox = ?1";
            let conversation: Option<Vec<u8>> = db
                .sql
                .query_row(sql, [queue.to_bytes()], |row| row.get(0))
                .optional()?;
            if let Some(id) = conversation {
                delete_conversation(db, &device, &ConversationId::from_bytes(id))?;
            }
            mailbox.retire(db)
        })
    }

    /// Whether the chat that receives here still exists.
    pub fn receives_on(&mut self, queue: QueueId) -> Result<bool> {
        self.store.transaction(|db| {
            let sql = "SELECT EXISTS (SELECT 1 FROM mailboxes WHERE queue = ?1)";
            Ok(db
                .sql
                .query_row(sql, [queue.to_bytes()], |row| row.get(0))?)
        })
    }

    /// Queues of deleted chats. Once the relay has deleted one, or does not know it,
    /// call [`Client::queue_deleted`].
    pub fn queues_to_delete(&mut self) -> Result<Vec<RetiredQueue>> {
        self.store.transaction(RetiredQueue::load_all)
    }

    pub fn queue_deleted(&mut self, queue: QueueId) -> Result<()> {
        self.store.transaction(|db| RetiredQueue::forget(db, queue))
    }

    /// Who the other side is.
    pub fn peer(&mut self, conversation: &ConversationId) -> Result<Identity> {
        self.store
            .transaction(|db| Device::open(db)?.peer(conversation))
    }

    /// The last `limit` messages of a conversation, oldest first.
    pub fn history(&mut self, conversation: &ConversationId, limit: u32) -> Result<Vec<Message>> {
        self.store
            .transaction(|db| read_history(db, conversation, limit))
    }

    /// Encrypts a text, saves it in the history and queues it for sending.
    pub fn send(&mut self, conversation: &ConversationId, text: &str) -> Result<()> {
        if text.len() > MAX_TEXT {
            return Err(Error::TooLong);
        }
        let content = Content::Text(text.to_owned());
        self.store.transaction(|db| {
            let envelope = enqueue(db, conversation, &content)?;
            let message = record(db, conversation, true, &content)?;
            let sql = "UPDATE outbox SET message = ?2 WHERE id = ?1";
            db.sql.execute(sql, params![envelope.to_bytes(), message])?;
            Ok(())
        })
    }

    /// The next envelope to give to the relay. Once the relay has it, call
    /// [`Client::sent`]. If it refuses, add the address to `skip` and go on:
    /// other conversations must not wait for this one.
    pub fn next_to_send(&mut self, skip: &[QueueAddress]) -> Result<Option<Envelope>> {
        self.store.transaction(|db| Outbox::new(db).oldest(skip))
    }

    pub fn sent(&mut self, id: EnvelopeId) -> Result<()> {
        self.store
            .transaction(|db| Outbox::new(db).confirm(id).map(drop))
    }

    /// The relay does not know the queue of this envelope. Returns `true` if it has
    /// been forgotten, or `false` if it must be tried again later.
    pub fn undeliverable(&mut self, id: EnvelopeId) -> Result<bool> {
        self.store.transaction(|db| Outbox::new(db).give_up(id))
    }

    /// How many envelopes are still to be sent.
    pub fn unsent(&mut self) -> Result<usize> {
        self.store.transaction(|db| Outbox::new(db).count())
    }

    /// The queues to fetch envelopes from, oldest first.
    pub fn mailboxes(&mut self) -> Result<Vec<Mailbox>> {
        self.store.transaction(Mailbox::load_all)
    }

    /// Processes an envelope fetched from one of the mailboxes.
    ///
    /// `Ok`, even if the envelope was refused, means that it has been dealt with
    /// and saved: tell the relay to delete it. `Err` means that this device had a
    /// problem, such as a full disk, and nothing changed: leave the envelope on
    /// the relay and try again later, or the message is lost.
    ///
    /// Envelopes for a chat that has been deleted have no effect.
    pub fn receive(
        &mut self,
        queue: QueueId,
        id: EnvelopeId,
        payload: &[u8],
    ) -> Result<Option<Event>> {
        let result = self.store.transaction(|db| {
            let inbox = Inbox::new(db);
            if inbox.is_duplicate(id)? {
                return Ok(None);
            }
            let Some(mailbox) = Mailbox::load(db, queue)? else {
                // The chat was deleted while this was on its way.
                return Ok(None);
            };
            let event = process(db, &mailbox, &mailbox.open(payload)?)?;
            inbox.mark_processed(id)?;
            Ok(event)
        });
        match result {
            Err(error) if error.blames_the_envelope() => Ok(Some(Event::Refused(error))),
            result => result,
        }
    }
}

fn process(db: &Transaction, mailbox: &Mailbox, message: &[u8]) -> Result<Option<Event>> {
    let device = Device::open(db)?;
    let queue = mailbox.address().queue().to_bytes();
    let row: Option<(Vec<u8>, bool)> = db
        .sql
        .query_row(
            "SELECT id, peer IS NOT NULL FROM conversations WHERE mailbox = ?1",
            [queue],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((conversation, connected)) = row else {
        let conversation = device.join(message)?;
        let sql = "INSERT INTO conversations (id, mailbox) VALUES (?1, ?2)";
        db.sql
            .execute(sql, params![conversation.as_bytes(), queue])?;
        let sql = "UPDATE mailboxes SET key_package = NULL WHERE queue = ?1";
        db.sql.execute(sql, [queue])?;
        return Ok(None);
    };

    let conversation = ConversationId::from_bytes(conversation);
    let plaintext = device.decrypt(&conversation, message)?;
    // From here on the message is genuine and its key is used up. That must be
    // saved even if the content is no use, so a problem is an event, not an error.
    let content = match Content::decode(&plaintext) {
        Ok(content) => content,
        Err(error) => return Ok(Some(Event::Refused(error))),
    };
    let event = match content {
        // Accepted once, so a conversation cannot be moved elsewhere later.
        Content::ReplyAddress(_) if connected => Event::Refused(Error::Rejected),
        Content::ReplyAddress(peer) => {
            if let Err(error) = ensure_same_relay(mailbox.address().relay(), &peer) {
                return Ok(Some(Event::Refused(error)));
            }
            db.sql.execute(
                "UPDATE conversations SET peer = ?2 WHERE id = ?1",
                params![conversation.as_bytes(), peer.to_string()],
            )?;
            let sql = "SELECT own_name != '' FROM mailboxes WHERE queue = ?1";
            if db.sql.query_row(sql, [queue], |row| row.get(0))? {
                send_name(db, &conversation)?;
            }
            Event::Connected(conversation)
        }
        Content::Closed => {
            let sql = "UPDATE conversations SET closed = 1 WHERE id = ?1";
            db.sql.execute(sql, [conversation.as_bytes()])?;
            Event::Closed(conversation)
        }
        Content::Name(name) => {
            db.sql.execute(
                "UPDATE conversations SET peer_name = ?2 WHERE id = ?1",
                params![conversation.as_bytes(), clean_name(&name)],
            )?;
            Event::Named(conversation)
        }
        Content::Text(_) => {
            record(db, &conversation, false, &content)?;
            Event::Message(conversation, content)
        }
    };
    Ok(Some(event))
}

fn read_history(
    db: &Transaction,
    conversation: &ConversationId,
    limit: u32,
) -> Result<Vec<Message>> {
    let sql = "SELECT outgoing, time, content,
                      EXISTS (SELECT 1 FROM outbox WHERE message = messages.number)
               FROM messages WHERE conversation = ?1 ORDER BY number DESC LIMIT ?2";
    let mut messages = db
        .sql
        .prepare(sql)?
        .query_map(params![conversation.as_bytes(), limit], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get::<_, Vec<u8>>(2)?,
                row.get(3)?,
            ))
        })?
        .map(|row| {
            let (outgoing, seconds, content, waiting) = row?;
            Ok(Message {
                outgoing,
                waiting,
                time: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
                content: Content::decode(&content).map_err(|_| Error::Damaged)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    messages.reverse();
    Ok(messages)
}

/// Where to write to the other side.
fn destination(db: &Transaction, conversation: &ConversationId) -> Result<Destination> {
    let sql = "SELECT peer, closed FROM conversations WHERE id = ?1";
    let (peer, closed): (Option<String>, bool) = db
        .sql
        .query_row(sql, [conversation.as_bytes()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?
        .ok_or(Error::UnknownConversation)?;
    if closed {
        return Err(Error::Closed);
    }
    let peer = peer.ok_or(Error::NotConnected)?;
    peer.parse().map_err(|_| Error::Damaged)
}

/// Deletes everything but its mailbox, and tells the other side if possible.
fn delete_conversation(
    db: &Transaction,
    device: &Device,
    conversation: &ConversationId,
) -> Result<()> {
    let id = conversation.as_bytes();
    // Before the messages: the outbox refers to them. Texts not sent yet stay here.
    let sql = "DELETE FROM outbox WHERE message IN
               (SELECT number FROM messages WHERE conversation = ?1)";
    db.sql.execute(sql, [id])?;
    match destination(db, conversation) {
        Ok(peer) => {
            enqueue(db, conversation, &Content::Closed)?;
            Outbox::new(db).orphan(peer.address())?;
        }
        // There is nobody to tell, or they were first.
        Err(Error::NotConnected | Error::Closed) => {}
        Err(error) => return Err(error),
    }
    device.delete_conversation(conversation)?;
    db.sql
        .execute("DELETE FROM messages WHERE conversation = ?1", [id])?;
    db.sql
        .execute("DELETE FROM conversations WHERE id = ?1", [id])?;
    Ok(())
}

/// Tells the other side what this device's owner is called in this conversation.
fn send_name(db: &Transaction, conversation: &ConversationId) -> Result<()> {
    let sql = "SELECT own_name FROM mailboxes JOIN conversations ON mailbox = queue
               WHERE conversations.id = ?1";
    let name: String = db
        .sql
        .query_row(sql, [conversation.as_bytes()], |row| row.get(0))?;
    enqueue(db, conversation, &Content::Name(name)).map(drop)
}

/// Encrypts for the other side and queues the result.
fn enqueue(
    db: &Transaction,
    conversation: &ConversationId,
    content: &Content,
) -> Result<EnvelopeId> {
    let peer = destination(db, conversation)?;
    let message = Device::open(db)?.encrypt(conversation, &content.encode())?;
    Outbox::new(db).push(&peer, &message)
}

/// Adds a message to the history and returns its number.
fn record(
    db: &Transaction,
    conversation: &ConversationId,
    outgoing: bool,
    content: &Content,
) -> Result<i64> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    // A clock set before 1970 is not worth losing a message for.
    let seconds = now.unwrap_or_default().as_secs();
    db.sql.execute(
        "INSERT INTO messages (conversation, outgoing, time, content) VALUES (?1, ?2, ?3, ?4)",
        params![conversation.as_bytes(), outgoing, seconds, content.encode()],
    )?;
    Ok(db.sql.last_insert_rowid())
}

/// Until relays can forward messages, both sides must use the same one: contacting
/// another would show it this device's IP address (ADR 0007).
fn ensure_same_relay(relay: &RelayAddress, peer: &Destination) -> Result<()> {
    if peer.address().relay() != relay {
        return Err(Error::OtherRelay);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Limits the database to `pages`, and returns its current size.
    fn limit(client: &mut Client, pages: u32) -> u32 {
        let work = |db: &Transaction| {
            db.sql.pragma_update(None, "max_page_count", pages)?;
            let count = |row: &rusqlite::Row| row.get(0);
            Ok(db.sql.pragma_query_value(None, "page_count", count)?)
        };
        client.store.transaction(work).unwrap()
    }

    fn run(client: &mut Client, sql: &str) {
        let work = |db: &Transaction| Ok(db.sql.execute_batch(sql)?);
        client.store.transaction(work).unwrap();
    }

    /// How many rows each table has, OpenMLS's included.
    fn rows(client: &mut Client) -> Vec<(String, u32)> {
        let work = |db: &Transaction| {
            let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name";
            let mut tables = db.sql.prepare(sql)?;
            let names = tables.query_map([], |row| row.get::<_, String>(0))?;
            let mut rows = Vec::new();
            for name in names {
                let name = name?;
                let sql = format!("SELECT count(*) FROM {name}");
                let count = db.sql.query_row(&sql, [], |row| row.get(0))?;
                rows.push((name, count));
            }
            Ok(rows)
        };
        client.store.transaction(work).unwrap()
    }

    #[test]
    fn a_deleted_chat_leaves_no_keys_and_no_messages() {
        let client = || Client::open(Store::in_memory().unwrap()).unwrap();
        let (mut alice, mut bob) = (client(), client());
        let empty = rows(&mut alice);
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();

        let queue = alice.invite(&relay).unwrap();
        let queue = queue.destination.address().queue();
        assert_ne!(rows(&mut alice), empty);
        alice.delete_chat(queue).unwrap();
        alice.queue_deleted(queue).unwrap();
        assert_eq!(rows(&mut alice), empty);

        let invite = alice.invite(&relay).unwrap();
        let queue = invite.destination.address().queue();
        let conversation = bob.accept(&invite, &relay).unwrap();
        bob.send(&conversation, "ciao").unwrap();
        while let Some(envelope) = bob.next_to_send(&[]).unwrap() {
            let received = alice.receive(queue, envelope.id, &envelope.payload);
            assert!(!matches!(received, Ok(Some(Event::Refused(_))) | Err(_)));
            bob.sent(envelope.id).unwrap();
        }
        alice.send(&conversation, "eccomi").unwrap();
        alice.delete_chat(queue).unwrap();
        let notice = alice.next_to_send(&[]).unwrap().unwrap();
        alice.sent(notice.id).unwrap();
        alice.queue_deleted(queue).unwrap();
        // Random ids of envelopes. They say nothing about the chat.
        run(&mut alice, "DELETE FROM inbox");
        assert_eq!(rows(&mut alice), empty);
    }

    #[test]
    fn a_failure_while_saving_keys_loses_nothing() {
        let client = || Client::open(Store::in_memory().unwrap()).unwrap();
        let (mut alice, mut bob) = (client(), client());
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let invite = alice.invite(&relay).unwrap();
        let queue = invite.destination.address().queue();
        let conversation = bob.accept(&invite, &relay).unwrap();
        bob.send(&conversation, "ciao").unwrap();

        while let Some(envelope) = bob.next_to_send(&[]).unwrap() {
            // Fails inside OpenMLS, whose errors also cover invalid messages.
            let fail = "CREATE TRIGGER fail BEFORE INSERT ON openmls_group_data
                        BEGIN SELECT RAISE(ABORT, 'disk failure'); END";
            run(&mut alice, fail);
            let result = alice.receive(queue, envelope.id, &envelope.payload);
            assert!(matches!(result, Err(Error::Storage(_))));

            run(&mut alice, "DROP TRIGGER fail");
            let result = alice.receive(queue, envelope.id, &envelope.payload);
            assert!(!matches!(result, Ok(Some(Event::Refused(_))) | Err(_)));
            bob.sent(envelope.id).unwrap();
        }
        assert_eq!(alice.history(&conversation, 10).unwrap().len(), 1);
    }

    #[test]
    fn a_full_disk_loses_nothing() {
        let client = || Client::open(Store::in_memory().unwrap()).unwrap();
        let (mut alice, mut bob) = (client(), client());
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let invite = alice.invite(&relay).unwrap();
        let queue = invite.destination.address().queue();
        let conversation = bob.accept(&invite, &relay).unwrap();
        let texts = ["short".to_owned(), "x".repeat(30_000), "last".to_owned()];
        for text in &texts {
            bob.send(&conversation, text).unwrap();
        }

        // Every envelope, the welcome included, first meets a full disk.
        let mut failures = 0;
        while let Some(envelope) = bob.next_to_send(&[]).unwrap() {
            let size = limit(&mut alice, 1);
            limit(&mut alice, size);
            let event = match alice.receive(queue, envelope.id, &envelope.payload) {
                Err(error) => {
                    assert_eq!(error, Error::Storage(rusqlite::ffi::SQLITE_FULL));
                    failures += 1;
                    limit(&mut alice, u32::MAX);
                    alice.receive(queue, envelope.id, &envelope.payload)
                }
                event => event,
            };
            assert!(!matches!(event, Ok(Some(Event::Refused(_))) | Err(_)));
            bob.sent(envelope.id).unwrap();
        }
        assert!(failures > 1, "the test must provoke failures");
        let history = alice.history(&conversation, 10).unwrap();
        let received: Vec<_> = history.into_iter().map(|message| message.content).collect();
        assert!(received == texts.map(Content::Text));
    }
}
