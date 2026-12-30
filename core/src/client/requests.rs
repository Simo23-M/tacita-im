//! Writing to someone without an invite, and receiving from strangers. See ADR 0027.
//!
//! Whoever wants to be found shares a [`PublicId`]. Anyone who has it can send one
//! request: a text, with an invite to answer. It is read at once, but a chat starts
//! only if the recipient accepts. Until then nothing tells the sender whether it was read.

use std::time::{Duration, SystemTime};

use rusqlite::{OptionalExtension as _, params};

use super::{
    Author, Client, Event, accept, company, create_invite, drafts, end_chats, nickname, now,
    profile, receipts, record_at, relays, rename, set_id,
};
use crate::address::{QueueId, RelayAddress};
use crate::content::{Content, MessageId, clean_name};
use crate::delivery::{EnvelopeId, Inbox, Outbox};
use crate::device::{Device, Identity};
use crate::invite::{Invite, PublicId};
use crate::mailbox::Mailbox;
use crate::request::Request;
use crate::store::Transaction;
use crate::{Error, Result};

/// How many can wait for an answer. The others are lost, or strangers could fill the disk.
pub const MAX_WAITING: u32 = 100;

/// Someone who wants to start a chat.
#[derive(Clone, PartialEq, Eq)]
pub struct Stranger {
    /// Identifies the request on this device.
    pub number: i64,
    /// Proved, unlike the name.
    pub identity: Identity,
    /// How they introduce themselves, or empty.
    pub name: String,
    pub text: String,
    /// When it arrived, by this device's clock.
    pub time: SystemTime,
    /// Whether this device's owner has already looked at it.
    pub seen: bool,
}

impl Client {
    /// This device's public id, if it has one.
    pub fn public_id(&mut self) -> Result<Option<PublicId>> {
        self.store.transaction(|db| {
            public_mailbox(db)?
                .map(|mailbox| {
                    Ok(PublicId {
                        destination: mailbox.destination()?,
                        identity: Device::open(db)?.identity(),
                    })
                })
                .transpose()
        })
    }

    /// Creates a public id, which lets anyone who has it send a request. If there is one
    /// already, it stops working.
    pub fn publish(&mut self, relay: &RelayAddress) -> Result<PublicId> {
        self.store.transaction(|db| {
            unpublish(db)?;
            let id = publish(db, relay)?;
            nickname::follow_public_id(db)?;
            Ok(id)
        })
    }

    /// Makes the public id stop working. The requests already here remain. Like
    /// [`Client::delete_chat`], it leaves a queue to delete.
    pub fn unpublish(&mut self) -> Result<()> {
        self.store.transaction(|db| {
            unpublish(db)?;
            nickname::follow_public_id(db)
        })
    }

    /// Sends a text to someone who has never heard of this device, and receives the answer
    /// on a new queue on `relay`. `own_name` is how to introduce oneself, or empty.
    ///
    /// Returns the queue that identifies the chat. What is written there with
    /// [`Client::write`] waits until they accept.
    pub fn request(
        &mut self,
        id: &PublicId,
        relay: &RelayAddress,
        own_name: &str,
        text: &str,
    ) -> Result<QueueId> {
        super::ensure_same_relay(relay, &id.destination)?;
        self.store.transaction(|db| {
            if company::is_ours(db)? {
                return Err(Error::MustWait);
            }
            let device = Device::open(db)?;
            if id.identity == device.identity() {
                return Err(Error::Rejected);
            }
            if knows(db, &id.identity)? {
                return Err(Error::AlreadyTalking);
            }
            let invite = create_invite(db, &device, relay)?;
            let queue = invite.destination.address().queue();
            let own_name = clean_name(own_name);
            let sql = "UPDATE mailboxes SET asked = ?2, own_name = ?3 WHERE queue = ?1";
            let params = params![queue.to_bytes(), id.identity.as_bytes(), own_name];
            profile::adopt(db, &own_name)?;
            db.sql.execute(sql, params)?;

            let request = Request {
                invite,
                name: own_name,
                text: text.to_owned(),
            };
            let sealed = request.encode(&device, &id.destination)?;
            let envelope = Outbox::new(db).push(&id.destination, &sealed)?;
            let content = Content::Text(request.text);
            drafts::add(
                db,
                queue,
                &content,
                Some((envelope, MessageId::of(&sealed)?)),
            )?;
            Ok(queue)
        })
    }

    /// The requests that wait for an answer, oldest first.
    pub fn strangers(&mut self) -> Result<Vec<Stranger>> {
        self.store.transaction(|db| {
            let sql = "SELECT number, identity, name, text, time, seen
                       FROM requests ORDER BY number";
            db.sql
                .prepare(sql)?
                .query_map([], |row| {
                    Ok(Stranger {
                        number: row.get(0)?,
                        identity: Identity::from_bytes(&row.get::<_, Vec<u8>>(1)?),
                        name: row.get(2)?,
                        text: row.get(3)?,
                        time: SystemTime::UNIX_EPOCH + Duration::from_secs(row.get(4)?),
                        seen: row.get(5)?,
                    })
                })?
                .map(|stranger| Ok(stranger?))
                .collect()
        })
    }

    /// Notes that this device's owner has seen every request.
    pub fn mark_strangers_seen(&mut self) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "UPDATE requests SET seen = 1 WHERE NOT seen";
            db.sql.execute(sql, [])?;
            Ok(())
        })
    }

    /// Starts the chat that a request asks for, with its text as the first message. It uses
    /// the relay of the public id. Returns the queue that identifies it.
    pub fn accept_stranger(&mut self, number: i64) -> Result<QueueId> {
        self.store.transaction(|db| {
            let (stranger, invite) = load(db, number)?;
            // They would not have asked if they still had the chat that there was then. One
            // from later is of two people who have asked each other.
            let name = end_chats(db, &stranger.identity, stranger.time + 1)?;
            let (queue, conversation) = accept(db, &invite, invite.destination.address().relay())?;
            // It was made for this device.
            let sql = "UPDATE conversations SET answered = 1 WHERE id = ?1";
            db.sql.execute(sql, [conversation.as_bytes()])?;
            let sql = "UPDATE conversations SET peer_name = ?2 WHERE id = ?1";
            db.sql
                .execute(sql, params![conversation.as_bytes(), stranger.name])?;
            let content = Content::Text(stranger.text);
            let message = record_at(db, &conversation, Author::Peer, &content, stranger.time)?;
            if let Some(name) = name {
                rename(db, queue, &name)?;
            }
            // Only now they learn that it has arrived.
            if let Some(id) = stranger.id {
                set_id(db, message, id)?;
                receipts::owe(db, &conversation, id)?;
            }
            forget(db, number)?;
            Ok(queue)
        })
    }

    /// Deletes a request. Whoever sent it is not told. If they are `unwanted`, no other will
    /// arrive from the same identity.
    pub fn refuse_stranger(&mut self, number: i64, unwanted: bool) -> Result<()> {
        self.store.transaction(|db| {
            let (stranger, _) = load(db, number)?;
            if unwanted {
                let sql = "INSERT OR IGNORE INTO unwanted (identity) VALUES (?1)";
                db.sql.execute(sql, [stranger.identity.as_bytes()])?;
            }
            forget(db, number)
        })
    }
}

/// Whether this queue is where requests arrive.
pub(super) fn is_public(db: &Transaction, queue: QueueId) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM public_id WHERE mailbox = ?1)";
    Ok(db
        .sql
        .query_row(sql, [queue.to_bytes()], |row| row.get(0))?)
}

/// Something has arrived at the public id. `None` if this is not its mailbox.
pub(super) fn receive(
    db: &Transaction,
    device: &Device,
    mailbox: &Mailbox,
    message: &[u8],
) -> Result<Option<Option<Event>>> {
    if !is_public(db, mailbox.address().queue())? {
        return Ok(None);
    }
    let (request, mark) = Request::decode(message, &mailbox.destination()?)?;
    super::ensure_same_relay(mailbox.address().relay(), &request.invite.destination)?;
    // A relay could keep an envelope and repeat it after the request has been answered.
    let (inbox, mark) = (Inbox::new(db), EnvelopeId::from_bytes(mark));
    if inbox.is_duplicate(mark)? {
        return Ok(Some(None));
    }
    inbox.mark_processed(mark)?;
    save(db, device, &request, MessageId::of(message)?).map(Some)
}

fn save(
    db: &Transaction,
    device: &Device,
    request: &Request,
    id: MessageId,
) -> Result<Option<Event>> {
    let identity = &request.invite.identity;
    if *identity == device.identity() {
        return Err(Error::Rejected);
    }
    let sql = "SELECT EXISTS (SELECT 1 FROM unwanted WHERE identity = ?1)
               OR EXISTS (SELECT 1 FROM conversations JOIN mailboxes ON mailbox = queue
                          WHERE peer_identity = ?1 AND blocked)";
    if db
        .sql
        .query_row(sql, [identity.as_bytes()], |row| row.get(0))?
    {
        return Ok(None);
    }
    let sql = "SELECT count(*) FROM requests WHERE identity != ?1";
    let waiting: u32 = db
        .sql
        .query_row(sql, [identity.as_bytes()], |row| row.get(0))?;
    if waiting >= MAX_WAITING {
        return Ok(Some(Event::Refused(Error::TooMany)));
    }
    // Only the last one from each, in the same place: insisting gains no attention.
    let sql = "INSERT INTO requests (identity, name, text, invite, time, id)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6)
               ON CONFLICT (identity) DO UPDATE SET
               name = excluded.name, text = excluded.text, invite = excluded.invite,
               id = excluded.id";
    db.sql.execute(
        sql,
        params![
            identity.as_bytes(),
            clean_name(&request.name),
            request.text,
            request.invite.to_bytes(),
            now(),
            id.to_bytes(),
        ],
    )?;
    Ok(Some(Event::Request))
}

struct Saved {
    identity: Identity,
    name: String,
    text: String,
    time: u64,
    /// Missing if it arrived before messages had one.
    id: Option<MessageId>,
}

fn load(db: &Transaction, number: i64) -> Result<(Saved, Invite)> {
    let sql = "SELECT identity, name, text, time, invite, id FROM requests WHERE number = ?1";
    let row = db.sql.query_row(sql, [number], |row| {
        let saved = Saved {
            identity: Identity::from_bytes(&row.get::<_, Vec<u8>>(0)?),
            name: row.get(1)?,
            text: row.get(2)?,
            time: row.get(3)?,
            id: row.get::<_, Option<_>>(5)?.map(MessageId::from_bytes),
        };
        Ok((saved, row.get::<_, Vec<u8>>(4)?))
    });
    let (saved, invite) = row.optional()?.ok_or(Error::UnknownConversation)?;
    let invite = Invite::from_bytes(&invite).map_err(|_| Error::Damaged)?;
    Ok((saved, invite))
}

fn forget(db: &Transaction, number: i64) -> Result<()> {
    let sql = "DELETE FROM requests WHERE number = ?1";
    db.sql.execute(sql, [number])?;
    Ok(())
}

/// Whether there is an open chat with someone, or a request to them without an answer.
fn knows(db: &Transaction, identity: &Identity) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM conversations WHERE peer_identity = ?1 AND NOT closed)
               OR EXISTS (SELECT 1 FROM mailboxes WHERE asked = ?1
                          AND queue NOT IN (SELECT mailbox FROM conversations))";
    Ok(db
        .sql
        .query_row(sql, [identity.as_bytes()], |row| row.get(0))?)
}

pub(super) fn public_mailbox(db: &Transaction) -> Result<Option<Mailbox>> {
    let sql = "SELECT mailbox FROM public_id";
    let queue = db.sql.query_row(sql, [], |row| row.get(0)).optional()?;
    match queue {
        Some(queue) => Mailbox::load(db, QueueId::from_bytes(queue)),
        None => Ok(None),
    }
}

/// Creates the public id. There must be none.
pub(super) fn publish(db: &Transaction, relay: &RelayAddress) -> Result<PublicId> {
    let mailbox = Mailbox::new(relay)?;
    mailbox.save(db)?;
    relays::used(db, relay)?;
    let sql = "INSERT INTO public_id (mailbox) VALUES (?1)";
    db.sql
        .execute(sql, [mailbox.address().queue().to_bytes()])?;
    Ok(PublicId {
        destination: mailbox.destination()?,
        identity: Device::open(db)?.identity(),
    })
}

pub(super) fn unpublish(db: &Transaction) -> Result<()> {
    if let Some(mailbox) = public_mailbox(db)? {
        db.sql.execute("DELETE FROM public_id", [])?;
        mailbox.retire(db)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::conversation_on;
    use super::*;
    use crate::store::Store;

    fn relay() -> RelayAddress {
        RelayAddress::new([1; 32], "relay.example").unwrap()
    }

    fn client() -> Client {
        Client::open(Store::in_memory().unwrap()).unwrap()
    }

    fn deliver(from: &mut Client, to: &mut Client) -> Vec<Option<Event>> {
        let mut events = Vec::new();
        while let Some(envelope) = from.next_to_send(&[]).unwrap() {
            from.sent(envelope.id).unwrap();
            let queue = envelope.to.queue();
            let event = to.receive(queue, envelope.id, &envelope.payload);
            events.push(event.unwrap());
        }
        events
    }

    /// Only a modified app does this.
    fn send(client: &mut Client, id: &PublicId, make: impl FnOnce(&Device) -> Vec<u8>) {
        let sent = client.store.transaction(|db| {
            let message = make(&Device::open(db)?);
            Outbox::new(db).push(&id.destination, &message)
        });
        sent.unwrap();
    }

    fn request(invite: &Invite) -> Request {
        Request {
            invite: invite.clone(),
            name: "Bob".into(),
            text: "ciao".into(),
        }
    }

    #[test]
    fn nobody_can_write_as_someone_else() {
        let (mut alice, mut bob, mut mallory) = (client(), client(), client());
        let id = alice.publish(&relay()).unwrap();
        // Bob gave it to Mallory for a chat between the two.
        let invite = bob.invite(&relay()).unwrap();
        send(&mut mallory, &id, |device| {
            request(&invite).encode(device, &id.destination).unwrap()
        });
        let refused = [Some(Event::Refused(Error::Rejected))];
        assert!(deliver(&mut mallory, &mut alice) == refused);

        // Bob wrote it to Mallory, who passes it on.
        let hers = mallory.publish(&relay()).unwrap();
        let mut passed = Vec::new();
        send(&mut bob, &hers, |device| {
            passed = request(&invite).encode(device, &hers.destination).unwrap();
            passed.clone()
        });
        assert!(deliver(&mut bob, &mut mallory) == [Some(Event::Request)]);
        send(&mut mallory, &id, |_| passed);
        assert!(deliver(&mut mallory, &mut alice) == refused);
        assert!(alice.strangers().unwrap().is_empty());
    }

    #[test]
    fn altered_requests_are_refused() {
        let (mut alice, mut bob) = (client(), client());
        let id = alice.publish(&relay()).unwrap();
        let invite = bob.invite(&relay()).unwrap();
        let encoded = bob.store.transaction(|db| {
            let device = Device::open(db)?;
            request(&invite).encode(&device, &id.destination)
        });
        let encoded = encoded.unwrap();
        for at in 0..encoded.len() {
            let mut altered = encoded.clone();
            altered[at] ^= 1;
            assert!(Request::decode(&altered, &id.destination).is_err(), "{at}");
            assert!(Request::decode(&encoded[..at], &id.destination).is_err());
        }
        let (request, _) = Request::decode(&encoded, &id.destination).unwrap();
        assert!(request.invite == invite && request.text == "ciao");
    }

    #[test]
    fn requests_that_the_app_would_not_send_are_refused() {
        let (mut alice, mut bob) = (client(), client());
        let id = alice.publish(&relay()).unwrap();
        // Answering would show this device's address to another relay.
        let elsewhere = RelayAddress::new([1; 32], "spy.example").unwrap();
        let invite = bob.invite(&elsewhere).unwrap();
        send(&mut bob, &id, |device| {
            request(&invite).encode(device, &id.destination).unwrap()
        });
        let refused = [Some(Event::Refused(Error::OtherRelay))];
        assert!(deliver(&mut bob, &mut alice) == refused);

        let invite = alice.invite(&relay()).unwrap();
        send(&mut alice, &id, |device| {
            request(&invite).encode(device, &id.destination).unwrap()
        });
        let envelope = alice.next_to_send(&[]).unwrap().unwrap();
        let queue = envelope.to.queue();
        let event = alice.receive(queue, envelope.id, &envelope.payload);
        assert!(event == Ok(Some(Event::Refused(Error::Rejected))));
        assert!(alice.strangers().unwrap().is_empty());
    }

    #[test]
    fn only_the_person_asked_can_answer() {
        let (mut alice, mut bob, mut mallory) = (client(), client(), client());
        let id = alice.publish(&relay()).unwrap();
        bob.request(&id, &relay(), "Bob", "ciao").unwrap();
        deliver(&mut bob, &mut alice);
        let number = alice.strangers().unwrap()[0].number;
        let invite = alice.store.transaction(|db| Ok(load(db, number)?.1));
        mallory.accept(&invite.unwrap(), &relay()).unwrap();
        let events = deliver(&mut mallory, &mut bob);
        assert!(events[0] == Some(Event::Refused(Error::Rejected)));
        assert!(!bob.chats().unwrap()[0].connected);
        // It has not used up the invite.
        alice.accept_stranger(number).unwrap();
        deliver(&mut alice, &mut bob);
        assert!(bob.chats().unwrap()[0].connected);
    }

    #[test]
    fn names_are_cleaned_on_both_sides() {
        let (mut alice, mut bob, mut mallory) = (client(), client(), client());
        let id = alice.publish(&relay()).unwrap();
        bob.request(&id, &relay(), " Bob\u{202e}\n", "ciao")
            .unwrap();
        assert_eq!(bob.chats().unwrap()[0].own_name, "Bob");
        let invite = mallory.invite(&relay()).unwrap();
        send(&mut mallory, &id, |device| {
            let request = Request {
                name: " Mallory\u{202e}\n".into(),
                ..request(&invite)
            };
            request.encode(device, &id.destination).unwrap()
        });
        deliver(&mut bob, &mut alice);
        deliver(&mut mallory, &mut alice);
        let names = alice.strangers().unwrap().into_iter().map(|it| it.name);
        assert_eq!(names.collect::<Vec<_>>(), ["Bob", "Mallory"]);
    }

    #[test]
    fn messages_keep_the_time_at_which_they_were_written() {
        let (mut alice, mut bob) = (client(), client());
        let id = alice.publish(&relay()).unwrap();
        let asked = bob.request(&id, &relay(), "Bob", "ciao").unwrap();
        deliver(&mut bob, &mut alice);
        let age = |client: &mut Client, sql| {
            let aged = client.store.transaction(|db| Ok(db.sql.execute(sql, [])?));
            assert_eq!(aged, Ok(1));
        };
        age(&mut bob, "UPDATE drafts SET time = 1000");
        age(&mut alice, "UPDATE requests SET time = 2000");
        let number = alice.strangers().unwrap()[0].number;
        let answered = alice.accept_stranger(number).unwrap();
        deliver(&mut alice, &mut bob);
        for (client, queue, seconds) in [(&mut bob, asked, 1000), (&mut alice, answered, 2000)] {
            let conversation = client.store.transaction(|db| conversation_on(db, queue));
            let history = client.history(&conversation.unwrap().unwrap(), 10).unwrap();
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
            assert_eq!(history[0].time, time);
        }
    }
}
