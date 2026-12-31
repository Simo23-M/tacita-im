//! Everything an app needs, one method per action.
//!
//! Each action is one database transaction. This is where the rule "save together
//! what belongs together" is applied, so apps should use [`Client`] and not the
//! modules below it. The actions about groups are in [`groups`], those about companies
//! in [`company`], those about photos and recordings in [`files`] and [`stickers`], those
//! about writing to someone who has not joined yet in `drafts.rs` and [`requests`], those
//! about calls in [`calls`], those about presenting oneself in [`profile`], those about the
//! relays to propose in [`relays`], those about having several devices in [`devices`] and
//! `circles.rs`, those about messages that disappear in [`timer`], those
//! about where chats are in the list in [`place`], those about finding what was said in
//! [`search`], those about a copy of the chats in [`backup`], those about keeping
//! others out of the app in [`lock`], and those about knowing and blocking people in `trust.rs`.

pub mod acts;
pub mod backup;
pub mod calls;
mod circles;
pub mod company;
pub mod devices;
mod drafts;
pub mod files;
pub mod groups;
pub mod lock;
pub mod nickname;
pub mod place;
pub mod profile;
mod receipts;
pub mod recovery;
pub mod relays;
pub mod requests;
pub mod search;
pub mod stickers;
pub mod timer;
mod trust;
pub mod wallpaper;

use std::num::NonZeroU32;
use std::time::{Duration, SystemTime};

use rusqlite::{OptionalExtension as _, params};

use crate::address::{QueueAddress, QueueId, RelayAddress};
use crate::content::{Content, MessageId, clean_name};
use crate::delivery::{Envelope, EnvelopeId, Inbox, Outbox};
use crate::device::{ConversationId, Device, Identity};
use crate::domain::{self, Verify};
use crate::extras::{Extras, MAX_MENTIONS};
use crate::invite::Invite;
use crate::mailbox::{Destination, Mailbox, RetiredQueue};
use crate::poll::Poll;
use crate::store::{Store, Transaction};
use crate::sync::Sync;
use crate::{Error, Result};

use acts::{Reaction, Vote};
use calls::{IncomingCall, OpenCall};
use company::Company;
use files::FileState;
use groups::Membership;
use place::Place;
use profile::PictureTag;
use wallpaper::Wallpaper;

/// Longest text accepted, in bytes, so that the envelope fits the relay's limit.
const MAX_TEXT: usize = 32 * 1024;

/// For how long after writing a message one can edit it (ADR 0047).
pub const EDITABLE: Duration = Duration::from_secs(15 * 60);

/// The latest time that this device keeps: the end of the year 9999.
const LATEST: u64 = 253_402_300_799;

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
    /// The other side has said how it wants to be called, or has another picture.
    Named(ConversationId),
    /// The other device has said which messages it has.
    Arrived(ConversationId),
    /// The other side has proved which domain it speaks for.
    Company(ConversationId),
    /// The file of a message has made progress.
    File(ConversationId),
    /// The members or the rules of a group have changed.
    Group(ConversationId),
    /// The other side is calling, or was: only the room of the call can tell. It is in the
    /// history as unanswered until [`Client::call_ended`].
    Call(ConversationId, IncomingCall),
    /// A member of this group has started a call. Whether it is still going on is for its
    /// room to say.
    GroupCall(ConversationId, OpenCall),
    /// Someone has written to the public id: see [`Client::strangers`].
    Request,
    /// Messages of this chat are not as they were: deleted, or with other reactions.
    Changed(ConversationId),
    /// This person has written or called here with another of their devices.
    Elsewhere(ConversationId),
    /// They have read this chat there.
    Seen(ConversationId),
    /// They have answered this call there, or it is over: its number in the history.
    CallElsewhere(ConversationId, i64),
    /// Anything may have changed because of another device of this person: the list of
    /// chats, the profile, the devices themselves.
    Synced,
    /// The first device has removed this one: nothing here should remain.
    Unlinked,
    /// The envelope was invalid, or from a newer version of Tacita.
    Refused(Error),
}

/// A message in the history.
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    /// Identifies it on this device.
    pub number: i64,
    /// What the others call it. Without it nobody can answer it.
    pub id: Option<MessageId>,
    /// Written on this device, not received.
    pub outgoing: bool,
    /// In a group, which member it is from. `None` if it is from this device, or in a
    /// chat between two people.
    pub sender: Option<Identity>,
    /// Not yet with the relay. Only possible if `outgoing`.
    pub waiting: bool,
    /// Whether the other device has said that it has it. `None` if it is not from this one,
    /// or if nobody will tell, as in groups.
    pub arrived: Option<bool>,
    /// By this device's clock.
    pub time: SystemTime,
    pub content: Content,
    /// Whether its author has changed it since.
    pub edited: bool,
    /// Set if `content` has a file.
    pub file: Option<FileState>,
    /// At most one for each person.
    pub reactions: Vec<Reaction>,
    /// The same, if it is a poll.
    pub votes: Vec<Vote>,
}

impl Message {
    /// Until when [`Client::edit`] can change it, whether or not that time is over. `None` if
    /// it never could.
    pub fn editable_until(&self) -> Option<SystemTime> {
        let editable = self.outgoing && self.id.is_some() && self.content.words().is_some();
        editable.then(|| self.time + EDITABLE)
    }
}

/// What others have edited in a chat after this person had read it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Revised {
    pub count: u32,
    /// The number of the latest of those messages.
    pub last: i64,
}

/// One entry in the list of chats. It starts as an invite that nobody has used, or as a
/// group that has not let this device in yet.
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
    /// Which picture of the other side to show, if there is one: see [`Client::picture`].
    pub picture: Option<PictureTag>,
    /// Whether this device's owner has compared the codes with the other person.
    pub verified: bool,
    /// Set if the other side is a company.
    pub company: Option<Company>,
    /// How many messages this device, if it is a company's, may still send before the
    /// other side writes.
    pub left: Option<u32>,
    /// The name of the group, if this is one.
    pub group: Option<String>,
    /// Missing until someone uses the invite.
    pub conversation: Option<ConversationId>,
    /// Whether it started with [`Client::request`]. Then until they accept there is no
    /// invite to give to anyone.
    pub asked: bool,
    /// Whether [`Client::send`] works already. [`Client::write`] works before too.
    pub connected: bool,
    /// Whether anything has come from the other side. If not, and this device has accepted an
    /// invite, someone else may have used it before.
    pub answered: bool,
    /// How long the messages written now last, if not for ever.
    pub lasting: Option<NonZeroU32>,
    /// Until when its owner does not want to be told of what arrives.
    pub muted: Option<SystemTime>,
    /// Where its owner keeps it.
    pub place: Place,
    /// What its owner sees behind the messages, if anything.
    pub wallpaper: Option<Wallpaper>,
    /// Whether an unread message mentions its owner.
    pub mentioned: bool,
    /// Set until [`Client::mark_read`].
    pub revised: Option<Revised>,
    /// Whether it comes from a copy: see [`Client::restore`].
    pub restored: bool,
    /// Whether it can only be read, because the other side has deleted it or this one has
    /// blocked it.
    pub closed: bool,
    /// Whether it was this device's owner who closed it.
    pub blocked: bool,
    /// Messages received and not yet marked with [`Client::mark_read`].
    pub unread: u32,
    pub last: Option<Message>,
}

pub struct Client {
    store: Store,
    /// Whether the global relay came with the app, and nobody can choose another.
    fixed_global: bool,
}

impl Client {
    /// Creates the device's identity if the database is new.
    pub fn open(store: Store) -> Result<Self> {
        Self::trusting(store, domain::verify)
    }

    /// Like [`Client::open`], but with another way to verify domains. Only for tests, which
    /// cannot sign for a real one.
    pub fn trusting(mut store: Store, verify: Verify) -> Result<Self> {
        store.verify = verify;
        store.global = relays::built_in();
        let fixed_global = store.global.is_some();
        if !fixed_global {
            store.global = store.transaction(relays::chosen_global)?;
        }
        store.transaction(|db| {
            let device = Device::open(db)?;
            relays::add_global(db)?;
            note_peers(db, &device)?;
            circles::offer_again(db)?;
            groups::show_skills(db, &device)?;
            // Before anyone can see them.
            timer::expire(db)
        })?;
        Ok(Self {
            store,
            fixed_global,
        })
    }

    /// Uses this as the global relay, instead of the one that comes with the app. For those
    /// who run their own, and for tests.
    pub fn with_global(mut self, relay: RelayAddress) -> Result<Self> {
        self.store.global = Some(relay);
        self.fixed_global = true;
        self.store.transaction(relays::add_global)?;
        Ok(self)
    }

    /// Of this device. See also [`Client::person`].
    pub fn identity(&mut self) -> Result<Identity> {
        self.store
            .transaction(|db| Ok(Device::open(db)?.identity()))
    }

    /// Creates an invite for one person, who will write to a new queue on `relay`.
    pub fn invite(&mut self, relay: &RelayAddress) -> Result<Invite> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            create_invite(db, &device, relay)
        })
    }

    /// The invites that nobody has used yet, oldest first.
    pub fn invites(&mut self) -> Result<Vec<Invite>> {
        self.store.transaction(|db| {
            let identity = Device::open(db)?.identity();
            let mut invites = Vec::new();
            for mailbox in Mailbox::load_all(db)? {
                let key_package: Option<Vec<u8>> = db.sql.query_row(
                    "SELECT CASE WHEN asked IS NOT NULL
                                OR EXISTS (SELECT 1 FROM groups WHERE mailbox = queue)
                            THEN NULL ELSE key_package END
                     FROM mailboxes WHERE queue = ?1",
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
        self.store
            .transaction(|db| Ok(accept(db, invite, relay)?.1))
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
            let sql = "SELECT queue, mailboxes.name, conversations.id,
                              conversations.id IN (SELECT id FROM writable)
                              OR peer IS NOT NULL
                              OR (groups.id = conversations.id AND inviter IS NULL),
                              coalesce(closed, 0),
                              (SELECT count(*) FROM messages WHERE number > seen
                               AND conversation = conversations.id AND NOT outgoing AND NOT note),
                              own_name, coalesce(peer_name, ''), groups.name,
                              peer_identity IN (SELECT identity FROM verified),
                              company, believed > ?1, blocked, asked IS NOT NULL, pictures.tag,
                              coalesce(answered, 1), muted, coalesce(lasting, 0), place,
                              EXISTS (SELECT 1 FROM messages WHERE number > seen AND mentioned
                                      AND conversation = conversations.id),
                              restored IS NOT NULL,
                              (SELECT count(*) FROM messages WHERE revised
                               AND conversation = conversations.id),
                              (SELECT max(number) FROM messages WHERE revised
                               AND conversation = conversations.id),
                              design, wallpapers.tag
                       FROM mailboxes LEFT JOIN conversations ON conversations.mailbox = queue
                       LEFT JOIN groups ON groups.mailbox = queue AND kind IN (0, 3)
                       LEFT JOIN pictures ON pictures.conversation = conversations.id
                       LEFT JOIN wallpapers ON wallpapers.mailbox = queue
                       WHERE queue NOT IN (SELECT mailbox FROM inner_mailboxes)
                       ORDER BY mailboxes.rowid";
            db.sql
                .prepare(sql)?
                .query_map([now()], |row| {
                    let id: Option<Vec<u8>> = row.get(2)?;
                    let domain: Option<String> = row.get(10)?;
                    let believed: Option<bool> = row.get(11)?;
                    let place = Place::read(row.get(18)?).map_err(|_| Error::Damaged);
                    let chat = Chat {
                        queue: QueueId::from_bytes(row.get(0)?),
                        name: row.get(1)?,
                        conversation: id.map(ConversationId::from_bytes),
                        connected: row.get::<_, Option<bool>>(3)?.unwrap_or_default(),
                        closed: row.get(4)?,
                        unread: row.get(5)?,
                        own_name: row.get(6)?,
                        peer_name: row.get(7)?,
                        group: row.get(8)?,
                        verified: row.get::<_, Option<bool>>(9)?.unwrap_or_default(),
                        company: None,
                        left: None,
                        blocked: row.get(12)?,
                        asked: row.get(13)?,
                        picture: row.get(14)?,
                        answered: row.get(15)?,
                        muted: until(row.get(16)?),
                        lasting: NonZeroU32::new(row.get(17)?),
                        place: Place::default(),
                        wallpaper: wallpaper::read(row.get(23)?, row.get(24)?),
                        mentioned: row.get(19)?,
                        revised: match row.get(22)? {
                            Some(last) => Some(Revised {
                                count: row.get(21)?,
                                last,
                            }),
                            None => None,
                        },
                        restored: row.get(20)?,
                        last: None,
                    };
                    Ok((chat, domain, believed.unwrap_or_default(), place))
                })?
                .map(|row| {
                    let (mut chat, domain, proven, place) = row?;
                    chat.place = place?;
                    if let Some(domain) = domain {
                        let domain = domain.parse().map_err(|_| Error::Damaged)?;
                        chat.company = Some(Company { domain, proven });
                    }
                    if let Some(conversation) = &chat.conversation {
                        chat.last = read_history(db, conversation, 1)?.pop();
                        chat.left = company::left_to_us(db, conversation)?;
                    } else if chat.group.is_none() && company::is_ours(db)? {
                        chat.left = Some(0);
                    }
                    if let Some(draft) = drafts::read(db, chat.queue)?.pop() {
                        chat.last = Some(draft);
                    }
                    Ok(chat)
                })
                .collect()
        })
    }

    /// Notes that this device's owner has seen every message in a chat.
    pub fn mark_read(&mut self, queue: QueueId) -> Result<()> {
        self.store.transaction(|db| {
            // The last one that the others can recognise, if anything was still to be read.
            let sql = "SELECT conversation, messages.id FROM messages
                       JOIN conversations ON conversation = conversations.id
                       JOIN mailboxes ON mailbox = queue
                       WHERE queue = ?1 AND messages.id IS NOT NULL AND NOT outgoing
                             AND (number > seen
                                  OR EXISTS (SELECT 1 FROM messages WHERE revised
                                             AND conversation = conversations.id))
                       ORDER BY number DESC LIMIT 1";
            let row = |row: &rusqlite::Row| {
                let (chat, id) = (row.get(0)?, row.get(1)?);
                Ok((ConversationId::from_bytes(chat), MessageId::from_bytes(id)))
            };
            let last = db.sql.query_row(sql, [queue.to_bytes()], row).optional()?;
            let sql = "UPDATE mailboxes SET seen = coalesce(
                           (SELECT max(number) FROM messages JOIN conversations
                            ON conversation = conversations.id WHERE mailbox = queue), seen)
                       WHERE queue = ?1";
            if db.sql.execute(sql, [queue.to_bytes()])? == 0 {
                return Err(Error::UnknownConversation);
            }
            if let Some(chat) = conversation_on(db, queue)? {
                timer::start(db, &chat)?;
                forget_revised(db, &chat, i64::MAX)?;
            }
            match last {
                Some((chat, id)) => devices::tell(db, &Sync::Read(chat, id)),
                None => Ok(()),
            }
        })
    }

    /// Stops telling of what arrives in a chat until a time, or starts again with `None`.
    /// Whoever writes there does not know.
    pub fn mute(&mut self, queue: QueueId, until: Option<SystemTime>) -> Result<()> {
        let until = until.map_or(0, seconds);
        self.store.transaction(|db| {
            set_muted(db, queue, until)?;
            match conversation_on(db, queue)? {
                Some(chat) => devices::tell(db, &Sync::Muted(chat, until)),
                None => Ok(()),
            }
        })
    }

    /// Changes what this device's owner calls the other side.
    pub fn rename(&mut self, queue: QueueId, name: &str) -> Result<()> {
        self.store.transaction(|db| rename(db, queue, name))
    }

    /// Deletes a chat, or an invite, with its messages and keys. If it is a group, this
    /// device leaves it, unless it is the only administrator among others. What remains is to
    /// send a last envelope that tells the other side, and to delete the queue from
    /// the relay: see [`Client::queues_to_delete`].
    pub fn delete_chat(&mut self, queue: QueueId) -> Result<()> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            let chat = conversation_on(db, queue)?;
            delete(db, &device, queue, Told::NotYet)?;
            match chat {
                Some(chat) => devices::tell(db, &Sync::Deleted(chat)),
                None => Ok(()),
            }
        })
    }

    /// Whether a chat still receives here: it exists and is not blocked.
    pub fn receives_on(&mut self, queue: QueueId) -> Result<bool> {
        self.store.transaction(|db| receives_on(db, queue))
    }

    /// Queues of deleted chats. Once the relay has deleted one, or does not know it,
    /// call [`Client::queue_deleted`].
    pub fn queues_to_delete(&mut self) -> Result<Vec<RetiredQueue>> {
        self.store.transaction(RetiredQueue::load_all)
    }

    pub fn queue_deleted(&mut self, queue: QueueId) -> Result<()> {
        self.store.transaction(|db| RetiredQueue::forget(db, queue))
    }

    /// Who the other side is: the identity of their first device.
    pub fn peer(&mut self, conversation: &ConversationId) -> Result<Identity> {
        self.store.transaction(|db| circles::peer(db, conversation))
    }

    /// The last `limit` messages of a conversation, oldest first.
    pub fn history(&mut self, conversation: &ConversationId, limit: u32) -> Result<Vec<Message>> {
        self.store
            .transaction(|db| read_history(db, conversation, limit))
    }

    /// Encrypts a text, saves it in the history and queues it for sending.
    pub fn send(&mut self, conversation: &ConversationId, text: &str) -> Result<()> {
        self.say(conversation, text, None, &[])
    }

    /// The same, in answer to a message of that conversation: its number.
    pub fn reply(&mut self, conversation: &ConversationId, to: i64, text: &str) -> Result<()> {
        self.say(conversation, text, Some(to), &[])
    }

    /// The same with everything that can go with a text: the number of the message that it
    /// answers and, in a group, the members whose attention it calls. Whoever is not there
    /// is left out.
    pub fn say(
        &mut self,
        conversation: &ConversationId,
        text: &str,
        answers: Option<i64>,
        mentions: &[Identity],
    ) -> Result<()> {
        if text.len() > MAX_TEXT {
            return Err(Error::TooLong);
        }
        self.store.transaction(|db| {
            let mut content = Content::Text(text.to_owned());
            if let Some(number) = answers {
                content = answering(db, conversation, number, content)?;
            }
            let mentions = present(db, conversation, mentions)?;
            if !mentions.is_empty() {
                content = content.with_extras(|extras| extras.mentions = mentions);
            }
            send(db, conversation, content)
        })
    }

    /// Asks a question to everyone in a chat, perhaps in answer to a message. Like texts.
    pub fn ask(
        &mut self,
        conversation: &ConversationId,
        poll: Poll,
        answers: Option<i64>,
    ) -> Result<()> {
        self.store.transaction(|db| {
            let mut content = Content::Poll(poll);
            if let Some(number) = answers {
                content = answering(db, conversation, number, content)?;
            }
            send(db, conversation, content)
        })
    }

    /// The message with this id, if this device still has it.
    pub fn find(
        &mut self,
        conversation: &ConversationId,
        id: MessageId,
    ) -> Result<Option<Message>> {
        self.store
            .transaction(|db| match number_of(db, conversation, id)? {
                Some(number) => Ok(read_until(db, conversation, number, 1)?.pop()),
                None => Ok(None),
            })
    }

    /// The next envelope to give to the relay. Once the relay has it, call
    /// [`Client::sent`]. If it refuses, add the address to `skip` and go on:
    /// other conversations must not wait for this one.
    pub fn next_to_send(&mut self, skip: &[QueueAddress]) -> Result<Option<Envelope>> {
        self.store.transaction(|db| {
            loop {
                let next = Outbox::new(db).oldest(skip)?;
                // Last, so that those of what arrives together leave together.
                if next.is_some() || !receipts::send(db)? {
                    return Ok(next);
                }
            }
        })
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
            let mailbox = match receives_on(db, queue)? {
                true => Mailbox::load(db, queue)?,
                false => None,
            };
            let Some(mailbox) = mailbox else {
                // The chat was deleted or blocked while this was on its way.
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

/// Creates a mailbox and an invite to it.
fn create_invite(db: &Transaction, device: &Device, relay: &RelayAddress) -> Result<Invite> {
    let mailbox = Mailbox::new(relay)?;
    mailbox.save(db)?;
    relays::used(db, relay)?;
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
}

fn accept(
    db: &Transaction,
    invite: &Invite,
    relay: &RelayAddress,
) -> Result<(QueueId, ConversationId)> {
    ensure_same_relay(relay, &invite.destination)?;
    let device = Device::open(db)?;
    let mailbox = Mailbox::new(relay)?;
    mailbox.save(db)?;
    relays::used(db, relay)?;
    let queue = mailbox.address().queue();
    let (conversation, welcome) =
        device.start_conversation(&invite.identity, &invite.key_package)?;
    Outbox::new(db).push(&invite.destination, &welcome)?;
    db.sql.execute(
        "INSERT INTO conversations (id, mailbox, peer, peer_identity, began, answered)
         VALUES (?1, ?2, ?3, ?4, ?5, 0)",
        params![
            conversation.as_bytes(),
            queue.to_bytes(),
            invite.destination.to_string(),
            invite.identity.as_bytes(),
            now(),
        ],
    )?;
    // Sent encrypted, so the relay cannot read it.
    let reply_to = Content::ReplyAddress(mailbox.destination()?);
    enqueue(db, &conversation, &reply_to)?;
    present_device(db, &device, &conversation)?;
    company::prove(db, &conversation)?;
    circles::start(db, &device, &conversation)?;
    Ok((queue, conversation))
}

/// Whoever is not the first device of its owner says who that is.
fn present_device(db: &Transaction, device: &Device, chat: &ConversationId) -> Result<()> {
    match device.owner() {
        Some(owner) => enqueue(db, chat, &Content::Owner(owner.clone())).map(drop),
        None => Ok(()),
    }
}

/// Those of these people who are in a group, each once, and without this one.
fn present(
    db: &Transaction,
    conversation: &ConversationId,
    people: &[Identity],
) -> Result<Vec<Identity>> {
    let mut present: Vec<Identity> = Vec::new();
    if people.is_empty() {
        return Ok(present);
    }
    if let Some(group) = Membership::find(db, conversation)? {
        let device = Device::open(db)?;
        let roster = group.roster(db, &device)?;
        let me = device.person();
        for person in people {
            let new = *person != me && !present.contains(person);
            if new && roster.has(person) && present.len() < MAX_MENTIONS {
                present.push(person.clone());
            }
        }
    }
    Ok(present)
}

/// Saves a new message in the history and queues it for sending.
fn send(db: &Transaction, conversation: &ConversationId, content: Content) -> Result<()> {
    if company::left_to_us(db, conversation)? == Some(0) {
        return Err(Error::MustWait);
    }
    let content = timer::dressed(db, conversation, content)?;
    let message = record(db, conversation, Author::Me, &content)?;
    files::send(db, conversation, message, &content)
}

/// Encrypts for everyone in a chat, whether two people or a group, and queues the result.
fn dispatch(db: &Transaction, conversation: &ConversationId, content: &Content) -> Result<Queued> {
    let Some(group) = Membership::find(db, conversation)? else {
        company::prove(db, conversation)?;
        return enqueue(db, conversation, content);
    };
    let device = Device::open(db)?;
    let queued = group.broadcast(db, &device, content)?;
    group.renew_if_due(db, &device)?;
    Ok(queued)
}

fn conversation_on(db: &Transaction, queue: QueueId) -> Result<Option<ConversationId>> {
    let sql = "SELECT id FROM conversations WHERE mailbox = ?1";
    let id = db
        .sql
        .query_row(sql, [queue.to_bytes()], |row| row.get(0))
        .optional()?;
    Ok(id.map(ConversationId::from_bytes))
}

fn receives_on(db: &Transaction, queue: QueueId) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM mailboxes WHERE queue = ?1 AND NOT blocked)";
    Ok(db
        .sql
        .query_row(sql, [queue.to_bytes()], |row| row.get(0))?)
}

fn process(db: &Transaction, mailbox: &Mailbox, message: &[u8]) -> Result<Option<Event>> {
    let device = Device::open(db)?;
    if let Some(event) = requests::receive(db, &device, mailbox, message)? {
        return Ok(event);
    }
    if let Some(event) = groups::receive(db, &device, mailbox, message)? {
        return Ok(event);
    }
    if let Some(event) = devices::receive(db, &device, mailbox, message)? {
        return Ok(event);
    }
    let queue = mailbox.address().queue().to_bytes();
    let Some(conversation) = conversation_on(db, mailbox.address().queue())? else {
        let conversation = device.join(message)?;
        let peer = device.peer(&conversation)?;
        let sql = "SELECT coalesce(asked = ?2, 1) FROM mailboxes WHERE queue = ?1";
        let expected: bool = db
            .sql
            .query_row(sql, params![queue, peer.as_bytes()], |row| row.get(0))?;
        if !expected {
            // Whoever answers a request must be who it was for.
            return Err(Error::Rejected);
        }
        db.sql.execute(
            "INSERT INTO conversations (id, mailbox, peer_identity, began)
             VALUES (?1, ?2, ?3, ?4)",
            params![conversation.as_bytes(), queue, peer.as_bytes(), now()],
        )?;
        let sql = "UPDATE mailboxes SET key_package = NULL WHERE queue = ?1";
        db.sql.execute(sql, [queue])?;
        return Ok(None);
    };

    let id = MessageId::of(message)?;
    let plaintext = match device.decrypt(&conversation, message) {
        // This device was never in the chat between two, or only its mailbox remains.
        Err(Error::UnknownConversation) => return Err(Error::Rejected),
        plaintext => plaintext?,
    };
    // From here on the message is genuine and its key is used up. That must be
    // saved even if the content is no use, so a problem is an event, not an error.
    let content = match Content::decode(&plaintext) {
        Ok(content) => content,
        Err(error) => return Ok(Some(Event::Refused(error))),
    };
    if !circles::may_use_pair(db, &device, &conversation)? {
        return Ok(Some(Event::Refused(Error::Rejected)));
    }
    let relay = mailbox.address().relay();
    // The other devices of this person are not here.
    if is_worth_telling(&content) && devices::has_others(db, &device)? {
        let content = content.clone().without_erase();
        devices::tell(db, &Sync::Told(conversation.clone(), id, content))?;
    }
    handle(db, &device, &conversation, relay, Origin::Pair, content, id)
}

/// How something from the other side of a chat has arrived.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// In the chat between two devices.
    Pair,
    /// In the group with all the devices of both people.
    Circle,
    /// Another device of this person has received it, and passes it on.
    Told,
}

/// Whether the other devices of this person need what has arrived only here. The rest is
/// between the two devices.
fn is_worth_telling(content: &Content) -> bool {
    !matches!(
        content,
        Content::ReplyAddress(_)
            | Content::Owner(_)
            | Content::Circle(_)
            | Content::CircleJoin(..)
            | Content::GroupJoin(..)
    ) && !is_local(content)
}

/// Whether it is something that each device writes for itself.
fn is_local(content: &Content) -> bool {
    matches!(
        content.body(),
        Content::Note(_)
            | Content::CallRecord(_)
            | Content::GroupCallRecord(_)
            | Content::Spent(_)
            | Content::Deleted
    )
}

/// The other side of a chat between two people says something.
fn handle(
    db: &Transaction,
    device: &Device,
    conversation: &ConversationId,
    relay: &RelayAddress,
    origin: Origin,
    content: Content,
    id: MessageId,
) -> Result<Option<Event>> {
    match handle_unless_wrong(db, device, conversation, relay, origin, content, id) {
        Err(error) if error.blames_the_envelope() => Ok(Some(Event::Refused(error))),
        result => result,
    }
}

/// Whatever fails because of the content does so before changing anything.
fn handle_unless_wrong(
    db: &Transaction,
    device: &Device,
    conversation: &ConversationId,
    relay: &RelayAddress,
    origin: Origin,
    content: Content,
    id: MessageId,
) -> Result<Option<Event>> {
    if is_local(&content) {
        return Err(Error::Rejected);
    }
    let sql = "UPDATE conversations SET answered = 1 WHERE id = ?1 AND NOT answered";
    db.sql.execute(sql, [conversation.as_bytes()])?;
    let conversation = conversation.clone();
    let event = match content {
        // About the two devices, and nobody else can speak for them.
        Content::ReplyAddress(_)
        | Content::Owner(_)
        | Content::Circle(_)
        | Content::CircleJoin(..)
            if origin != Origin::Pair =>
        {
            return Err(Error::Rejected);
        }
        Content::ReplyAddress(peer) => {
            let sql = "SELECT peer IS NOT NULL FROM conversations WHERE id = ?1";
            let id = conversation.as_bytes();
            // Accepted once, so a conversation cannot be moved elsewhere later.
            if db.sql.query_row(sql, [id], |row| row.get(0))? {
                return Err(Error::Rejected);
            }
            ensure_same_relay(relay, &peer)?;
            let sql = "UPDATE conversations SET peer = ?2 WHERE id = ?1";
            db.sql.execute(sql, params![id, peer.to_string()])?;
            present_device(db, device, &conversation)?;
            company::prove(db, &conversation)?;
            if !profile::present(db, &conversation)? {
                // They must know in any case that it was not someone else who used the invite.
                enqueue(db, &conversation, &Content::Arrived(Vec::new()))?;
            }
            drafts::leave(db, &conversation)?;
            circles::start(db, device, &conversation)?;
            Event::Connected(conversation)
        }
        Content::Owner(owner) => {
            devices::owned(db, device, &conversation, &owner)?;
            Event::Named(conversation)
        }
        Content::Circle(circle) => {
            circles::offered(db, device, &conversation, &circle)?;
            return Ok(None);
        }
        Content::CircleJoin(circle, key_package) => {
            if !circles::accepted(db, device, &conversation, &circle, key_package)? {
                return Err(Error::Rejected);
            }
            return Ok(None);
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
        Content::Picture(picture) => profile::pictured(db, &conversation, &picture)?,
        Content::Arrived(ids) => {
            receipts::received(db, &conversation, &ids)?;
            Event::Arrived(conversation)
        }
        Content::Lasting(seconds) => {
            timer::changed(db, &conversation, Author::Peer, seconds)?;
            Event::Changed(conversation)
        }
        Content::Act(message, act) => {
            return acts::arrived(db, &conversation, Author::Peer, message, &act);
        }
        // Another device has already passed it on, or the other side has sent it to all.
        _ if number_of(db, &conversation, id)?.is_some() => return Ok(None),
        // Also from modified apps: the others do not send these.
        Content::Text(_)
        | Content::Media(_)
        | Content::Reply(..)
        | Content::With(..)
        | Content::Once(..)
        | Content::Poll(_)
        | Content::Later
        | Content::GroupInvite(..)
            if !company::may_write(db, &conversation)? =>
        {
            Event::Refused(Error::MustWait)
        }
        Content::GroupInvite(..) | Content::GroupJoin(..)
            if company::is_theirs(db, &conversation)? || company::is_ours(db)? =>
        {
            Event::Refused(Error::NoCompanies)
        }
        Content::Company(domain, proof) => company::proved(db, &conversation, &domain, &proof)?,
        Content::GroupInvite(ref group, ref name) => {
            groups::offered(db, &conversation, group, name)?;
            keep(db, &conversation, Author::Peer, &content, id)?;
            receipts::owe(db, &conversation, id)?;
            Event::Message(conversation, content)
        }
        Content::GroupJoin(group, key_package) => {
            return match groups::accepted(db, device, &conversation, &group, key_package)? {
                // Every device of this person hears it, and one had sent the invite.
                Event::Refused(Error::Rejected) if origin == Origin::Circle => Ok(None),
                event => Ok(Some(event)),
            };
        }
        Content::Call(secret) => calls::arrived(db, relay, &conversation, (origin, secret), id)?,
        Content::GroupCall(_)
        | Content::Note(_)
        | Content::CallRecord(_)
        | Content::GroupCallRecord(_)
        | Content::Spent(_)
        | Content::Deleted => return Err(Error::Rejected),
        Content::Text(_)
        | Content::Media(_)
        | Content::Reply(..)
        | Content::With(..)
        | Content::Once(..)
        | Content::Poll(_)
        | Content::Later => {
            let there = keep(db, &conversation, Author::Peer, &content, id)?;
            receipts::owe(db, &conversation, id)?;
            // A company may have been waiting for this.
            drafts::leave(db, &conversation)?;
            arrival(conversation, content, there)
        }
    };
    Ok(Some(event))
}

/// What to say of a message that has arrived, `there` being whether it is still as it came.
fn arrival(conversation: ConversationId, content: Content, there: bool) -> Event {
    match there {
        true => Event::Message(conversation, content),
        false => Event::Changed(conversation),
    }
}

/// This person has said something with another device: it is theirs here too.
fn record_by_us(
    db: &Transaction,
    chat: &ConversationId,
    content: Content,
    id: MessageId,
) -> Result<Option<Event>> {
    if number_of(db, chat, id)?.is_some() {
        return Ok(None);
    }
    match content {
        content @ (Content::Text(_)
        | Content::Media(_)
        | Content::Reply(..)
        | Content::With(..)
        | Content::Once(..)
        | Content::Poll(_)
        | Content::Later
        | Content::GroupInvite(..)) => {
            // Whoever sends it has no reason to look at it again.
            keep(db, chat, Author::Me, &content.spent(), id)?;
        }
        Content::Lasting(seconds) => timer::changed(db, chat, Author::Me, seconds)?,
        Content::Act(message, act) => {
            return acts::arrived(db, chat, Author::Me, message, &act);
        }
        Content::Call(_) => calls::by_us(db, chat, id)?,
        Content::GroupCall(room) => {
            let call = calls::opened(db, chat, Author::Me, room)?;
            set_id(db, call.record, id)?;
        }
        // The others hear the rest in their own way, or it is not for this person.
        _ => return Ok(None),
    }
    Ok(Some(Event::Elsewhere(chat.clone())))
}

fn read_history(
    db: &Transaction,
    conversation: &ConversationId,
    limit: u32,
) -> Result<Vec<Message>> {
    read_until(db, conversation, i64::MAX, limit)
}

/// The same, but up to the message with this number.
fn read_until(
    db: &Transaction,
    conversation: &ConversationId,
    last: i64,
    limit: u32,
) -> Result<Vec<Message>> {
    let sql = "SELECT outgoing, time, content,
                      NOT delivered
                      AND (EXISTS (SELECT 1 FROM outbox WHERE message = messages.number)
                           OR coalesce(state = 0, 0)),
                      sender, number, state, done, size, id,
                      CASE WHEN outgoing AND id IS NOT NULL
                           AND conversation NOT IN (SELECT id FROM groups)
                      THEN arrived END,
                      edits > 0
               FROM messages LEFT JOIN files ON files.message = number
               WHERE conversation = ?1 AND number <= ?3 ORDER BY number DESC LIMIT ?2";
    let mut messages = db
        .sql
        .prepare(sql)?
        .query_map(params![conversation.as_bytes(), limit, last], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get::<_, Vec<u8>>(2)?,
                row.get(3)?,
                row.get::<_, Option<Vec<u8>>>(4)?,
                row.get(5)?,
                match row.get::<_, Option<u8>>(6)? {
                    Some(state) => Some((state, row.get(7)?, row.get(8)?)),
                    None => None,
                },
                row.get::<_, Option<_>>(9)?,
                (row.get(10)?, row.get(11)?),
            ))
        })?
        .map(|row| {
            let (outgoing, seconds, content, waiting, sender, number, file, id, more) = row?;
            let (arrived, edited) = more;
            let content = Content::decode(&content).map_err(|_| Error::Damaged)?;
            // Of one that was opened, only what the relay must still erase is left.
            let file = file.filter(|_| content.media().is_some());
            let file = file.map(|(state, done, size)| FileState::read(state, done, size));
            Ok(Message {
                number,
                id: id.map(MessageId::from_bytes),
                arrived,
                outgoing,
                sender: sender.map(|identity| Identity::from_bytes(&identity)),
                waiting,
                time: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
                content,
                edited,
                file: file.transpose()?,
                reactions: Vec::new(),
                votes: Vec::new(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    messages.reverse();
    if let [first, .., last] | [first @ last] = &messages[..] {
        let (first, last) = (first.number, last.number);
        let place = |messages: &[Message], number| {
            let place = messages.binary_search_by_key(&number, |message| message.number);
            place.map_err(|_| Error::Damaged)
        };
        for (number, reaction) in acts::reactions(db, conversation, first, last)? {
            let place = place(&messages, number)?;
            messages[place].reactions.push(reaction);
        }
        for (number, vote) in acts::votes(db, conversation, first, last)? {
            let place = place(&messages, number)?;
            messages[place].votes.push(vote);
        }
    }
    Ok(messages)
}

/// This person has seen the chat again, up to a message.
fn forget_revised(db: &Transaction, chat: &ConversationId, up_to: i64) -> Result<()> {
    let sql = "UPDATE messages SET revised = 0
               WHERE revised AND conversation = ?1 AND number <= ?2";
    db.sql.execute(sql, params![chat.as_bytes(), up_to])?;
    Ok(())
}

/// Fails if one cannot write to the other side now.
fn check_writable(db: &Transaction, conversation: &ConversationId) -> Result<()> {
    let sql = "SELECT closed, id IN (SELECT id FROM writable) FROM conversations WHERE id = ?1";
    let row = db.sql.query_row(sql, [conversation.as_bytes()], |row| {
        Ok((row.get(0)?, row.get(1)?))
    });
    match row.optional()?.ok_or(Error::UnknownConversation)? {
        (true, _) => Err(Error::Closed),
        (false, false) => Err(Error::NotConnected),
        (false, true) => Ok(()),
    }
}

/// The relay of a chat, which is the same for everyone in it.
fn relay_of(db: &Transaction, conversation: &ConversationId) -> Result<RelayAddress> {
    let mailbox = Mailbox::load(db, queue_of(db, conversation)?)?.ok_or(Error::Damaged)?;
    Ok(mailbox.address().relay().clone())
}

/// The queue that identifies a chat on this device.
fn queue_of(db: &Transaction, conversation: &ConversationId) -> Result<QueueId> {
    let sql = "SELECT mailbox FROM conversations WHERE id = ?1";
    let queue = db
        .sql
        .query_row(sql, [conversation.as_bytes()], |row| row.get(0));
    let queue = queue.optional()?.ok_or(Error::UnknownConversation)?;
    Ok(QueueId::from_bytes(queue))
}

/// The number that a message has on this device.
fn number_of(
    db: &Transaction,
    conversation: &ConversationId,
    id: MessageId,
) -> Result<Option<i64>> {
    let sql = "SELECT number FROM messages WHERE conversation = ?1 AND id = ?2";
    let params = params![conversation.as_bytes(), id.to_bytes()];
    Ok(db.sql.query_row(sql, params, |row| row.get(0)).optional()?)
}

/// Whether the others already know what this device is about to do.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Told {
    NotYet,
    /// Another device of this person has done the same, and told them.
    Already,
}

/// Deletes a chat, or an invite, and its mailbox.
fn delete(db: &Transaction, device: &Device, queue: QueueId, told: Told) -> Result<()> {
    let mailbox = Mailbox::load(db, queue)?.ok_or(Error::UnknownConversation)?;
    let sql = "SELECT key_package FROM mailboxes WHERE queue = ?1";
    let unused: Option<Vec<u8>> = db
        .sql
        .query_row(sql, [queue.to_bytes()], |row| row.get(0))?;
    if let Some(key_package) = unused {
        // Whoever still has the invite can no longer use it.
        device.delete_key_package(&key_package)?;
    }
    drafts::forget(db, queue)?;
    if let Some(id) = conversation_on(db, queue)? {
        delete_conversation(db, device, queue, &id, told)?;
    } else {
        groups::leave(db, device, queue, told)?;
    }
    mailbox.retire(db)
}

/// Deletes everything but its mailbox, and tells the other side if possible.
fn delete_conversation(
    db: &Transaction,
    device: &Device,
    queue: QueueId,
    conversation: &ConversationId,
    told: Told,
) -> Result<()> {
    let id = conversation.as_bytes();
    // Before the messages: the outbox refers to them. Texts not sent yet stay here.
    let sql = "DELETE FROM outbox WHERE message IN
               (SELECT number FROM messages WHERE conversation = ?1)";
    db.sql.execute(sql, [id])?;
    let peer = match groups::leave(db, device, queue, told)? {
        true => None,
        false => {
            farewell(db, device, conversation, told)?;
            Some(circles::peer(db, conversation)?)
        }
    };
    circles::forget(db, device, conversation)?;
    device.delete_conversation(conversation)?;
    files::forget(db, conversation)?;
    profile::forget(db, conversation)?;
    acts::forget_all_answers(db, conversation)?;
    db.sql
        .execute("DELETE FROM early_acts WHERE conversation = ?1", [id])?;
    db.sql
        .execute("DELETE FROM receipts WHERE conversation = ?1", [id])?;
    db.sql
        .execute("DELETE FROM messages WHERE conversation = ?1", [id])?;
    db.sql
        .execute("DELETE FROM conversations WHERE id = ?1", [id])?;
    peer.map_or(Ok(()), |peer| trust::forget(db, &peer))
}

fn rename(db: &Transaction, queue: QueueId, name: &str) -> Result<()> {
    let sql = "UPDATE mailboxes SET name = ?2 WHERE queue = ?1";
    if db.sql.execute(sql, params![queue.to_bytes(), name])? == 0 {
        return Err(Error::UnknownConversation);
    }
    match conversation_on(db, queue)? {
        Some(chat) => devices::tell(db, &Sync::Name(chat, name.to_owned())),
        None => Ok(()),
    }
}

fn set_muted(db: &Transaction, queue: QueueId, until: u64) -> Result<()> {
    let sql = "UPDATE mailboxes SET muted = ?2 WHERE queue = ?1";
    match db
        .sql
        .execute(sql, params![queue.to_bytes(), until.min(LATEST)])?
    {
        0 => Err(Error::UnknownConversation),
        _ => Ok(()),
    }
}

/// A time in the future as saved, or `None` if it has passed.
fn until(saved: u64) -> Option<SystemTime> {
    (saved > now()).then(|| at(saved))
}

/// A time as saved.
fn at(saved: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(saved.min(LATEST))
}

/// The last thing sent in a chat between two people.
fn farewell(
    db: &Transaction,
    device: &Device,
    conversation: &ConversationId,
    told: Told,
) -> Result<()> {
    let circle = circles::ready(db, conversation)?;
    // Without a circle, only the device that has the chat can say it, whoever decided.
    let ours = told == Told::NotYet || circle.is_none();
    match check_writable(db, conversation) {
        Ok(()) if ours => {
            enqueue(db, conversation, &Content::Closed)?;
            match circle {
                Some(circle) => circle.orphan(db, device)?,
                None => Outbox::new(db).orphan(pair_address(db, conversation)?.address())?,
            }
        }
        // They know, there is nobody to tell, or they were first.
        Ok(()) | Err(Error::NotConnected | Error::Closed) => {}
        Err(error) => return Err(error),
    }
    groups::forget_contact(db, conversation)
}

/// Ends the open chats with someone who no longer has them: those that began before a time, in
/// seconds since 1970. They can be read, and whoever has one of their old devices is told.
/// Returns what the last one was called here, if its owner had chosen.
fn end_chats(db: &Transaction, peer: &Identity, before: u64) -> Result<Option<String>> {
    let sql = "SELECT id, name FROM conversations JOIN mailboxes ON mailbox = queue
               WHERE peer_identity = ?1 AND NOT closed AND began < ?2
               ORDER BY conversations.rowid";
    let before = i64::try_from(before).unwrap_or(i64::MAX);
    let chats: Vec<(Vec<u8>, String)> = db
        .sql
        .prepare(sql)?
        .query_map(params![peer.as_bytes(), before], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let device = Device::open(db)?;
    let mut last = None;
    for (id, name) in chats {
        let chat = ConversationId::from_bytes(id);
        farewell(db, &device, &chat, Told::NotYet)?;
        let sql = "UPDATE conversations SET closed = 1 WHERE id = ?1";
        db.sql.execute(sql, [chat.as_bytes()])?;
        // As if they had said it. Nobody answers it, so it needs no id.
        let nothing = MessageId::from_bytes([0; 16]);
        devices::tell(db, &Sync::Told(chat, nothing, Content::Closed))?;
        last = Some(name).filter(|name| !name.is_empty());
    }
    Ok(last)
}

/// A message on its way.
struct Queued {
    id: MessageId,
    /// One for each recipient.
    envelopes: Vec<EnvelopeId>,
}

/// Encrypts for the other side, and for the other devices of this person, and queues the
/// result.
fn enqueue(db: &Transaction, conversation: &ConversationId, content: &Content) -> Result<Queued> {
    check_writable(db, conversation)?;
    let device = Device::open(db)?;
    if let Some(circle) = circles::ready(db, conversation)? {
        let queued = circle.broadcast(db, &device, content)?;
        circle.renew_if_due(db, &device)?;
        return Ok(queued);
    }
    let queued = enqueue_pair(db, conversation, content)?;
    let message = matches!(
        content.body(),
        Content::Text(_)
            | Content::Media(_)
            | Content::Once(..)
            | Content::Poll(_)
            | Content::GroupInvite(..)
            | Content::Call(_)
            | Content::Act(..)
            | Content::Lasting(_)
    );
    if message && devices::has_others(db, &device)? {
        let content = content.clone().without_erase();
        devices::tell(db, &Sync::Said(conversation.clone(), queued.id, content))?;
    }
    Ok(queued)
}

/// The same, but only for the device with which the chat began.
fn enqueue_pair(
    db: &Transaction,
    conversation: &ConversationId,
    content: &Content,
) -> Result<Queued> {
    let peer = pair_address(db, conversation)?;
    let message = Device::open(db)?.encrypt(conversation, &content.encode())?;
    Ok(Queued {
        id: MessageId::of(&message)?,
        envelopes: vec![Outbox::new(db).push(&peer, &message)?],
    })
}

/// Where the device with which the chat began receives.
fn pair_address(db: &Transaction, conversation: &ConversationId) -> Result<Destination> {
    let sql = "SELECT peer FROM conversations WHERE id = ?1";
    let peer: Option<String> = db
        .sql
        .query_row(sql, [conversation.as_bytes()], |row| row.get(0))?;
    let peer = peer.ok_or(Error::NotConnected)?;
    peer.parse().map_err(|_| Error::Damaged)
}

/// Makes a message answer another of the same conversation.
fn answering(
    db: &Transaction,
    conversation: &ConversationId,
    to: i64,
    body: Content,
) -> Result<Content> {
    let sql = "SELECT id FROM messages WHERE number = ?1 AND conversation = ?2";
    let id = db
        .sql
        .query_row(sql, params![to, conversation.as_bytes()], |row| row.get(0));
    let id: Option<[u8; 16]> = id.optional()?.flatten();
    let id = MessageId::from_bytes(id.ok_or(Error::CannotAnswer)?);
    Ok(Content::Reply(id, Box::new(body)))
}

fn set_id(db: &Transaction, message: i64, id: MessageId) -> Result<()> {
    let sql = "UPDATE messages SET id = ?2 WHERE number = ?1";
    db.sql.execute(sql, params![message, id.to_bytes()])?;
    Ok(())
}

/// Who a message in the history is from.
#[derive(Clone, Copy)]
enum Author<'a> {
    Me,
    /// The other side of a chat between two people.
    Peer,
    Member(&'a Identity),
}

/// Adds a message to the history and returns its number.
fn record(
    db: &Transaction,
    conversation: &ConversationId,
    author: Author,
    content: &Content,
) -> Result<i64> {
    record_at(db, conversation, author, content, now())
}

/// The same for a message written or received earlier.
fn record_at(
    db: &Transaction,
    conversation: &ConversationId,
    author: Author,
    content: &Content,
    time: u64,
) -> Result<i64> {
    let sender = match author {
        Author::Member(identity) => Some(identity.as_bytes()),
        Author::Me | Author::Peer => None,
    };
    let ours = matches!(author, Author::Me);
    let note = matches!(content, Content::Note(_));
    let mentioned = match content.extras() {
        Some(Extras { mentions, .. }) if !ours && !mentions.is_empty() => {
            mentions.contains(&Device::open(db)?.person())
        }
        _ => false,
    };
    if !note {
        place::bring_back(db, conversation, ours)?;
    }
    // From now also for what was written earlier: it is leaving now.
    let (lasting, expires) = timer::columns(content, ours, now());
    let sql = "UPDATE numbering SET last = last + 1 RETURNING last";
    let number: i64 = db.sql.query_row(sql, [], |row| row.get(0))?;
    db.sql.execute(
        "INSERT INTO messages (conversation, outgoing, sender, note, time, content, number,
                               lasting, expires, mentioned)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            conversation.as_bytes(),
            ours,
            sender,
            note,
            time,
            content.encode(),
            number,
            lasting,
            expires,
            mentioned
        ],
    )?;
    Ok(number)
}

/// Adds an incoming message to the history, and starts fetching its file. Returns whether it
/// is still as it came: it may have been deleted before.
fn keep(
    db: &Transaction,
    conversation: &ConversationId,
    author: Author,
    content: &Content,
    id: MessageId,
) -> Result<bool> {
    let message = record(db, conversation, author, content)?;
    set_id(db, message, id)?;
    if let Some(media) = content.media() {
        files::arrived(db, message, media)?;
    }
    acts::catch_up(db, conversation, id)?;
    devices::catch_up(db, conversation, id)?;
    let sql = "SELECT EXISTS (SELECT 1 FROM messages WHERE number = ?1 AND content = ?2)";
    let params = params![message, content.encode()];
    Ok(db.sql.query_row(sql, params, |row| row.get(0))?)
}

/// Seconds since 1970.
fn now() -> u64 {
    seconds(SystemTime::now())
}

fn seconds(time: SystemTime) -> u64 {
    let time = time.duration_since(SystemTime::UNIX_EPOCH);
    // A clock set before then is not worth losing a message for.
    time.unwrap_or_default().as_secs()
}

/// Records who the other side is in chats from before groups existed.
fn note_peers(db: &Transaction, device: &Device) -> Result<()> {
    let sql = "SELECT id FROM conversations
               WHERE peer_identity IS NULL AND id NOT IN (SELECT id FROM groups)";
    let ids: Vec<Vec<u8>> = db
        .sql
        .prepare(sql)?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in ids {
        // From before groups, so between two devices.
        let peer = device.peer(&ConversationId::from_bytes(id.clone()))?;
        let sql = "UPDATE conversations SET peer_identity = ?2 WHERE id = ?1";
        db.sql.execute(sql, params![id, peer.as_bytes()])?;
    }
    Ok(())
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
    use std::collections::HashMap;

    use super::*;
    use crate::client::files::Manner;
    use crate::content::Note;
    use crate::device::groups::{Card, MAX_MEMBERS};

    /// Limits the database to `pages`, and returns its current size.
    fn limit(client: &mut Client, pages: u32) -> u32 {
        let work = |db: &Transaction| {
            db.sql.pragma_update(None, "max_page_count", pages)?;
            let count = |row: &rusqlite::Row| row.get(0);
            Ok(db.sql.pragma_query_value(None, "page_count", count)?)
        };
        client.store.transaction(work).unwrap()
    }

    fn execute(client: &mut Client, sql: &str) {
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
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        // It stays among those to propose.
        alice.add_relay(&relay).unwrap();
        let empty = rows(&mut alice);
        bob.set_profile_picture(&[1, 2, 3]).unwrap();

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
        while let Some(envelope) = alice.next_to_send(&[]).unwrap() {
            alice.sent(envelope.id).unwrap();
        }
        alice.send(&conversation, "eccomi").unwrap();
        let photo = crate::media::photo();
        alice
            .send_file(&conversation, photo, b"photo", Manner::default())
            .unwrap();
        alice.delete_chat(queue).unwrap();
        let notice = alice.next_to_send(&[]).unwrap().unwrap();
        alice.sent(notice.id).unwrap();
        alice.queue_deleted(queue).unwrap();
        // Random ids of envelopes. They say nothing about the chat.
        execute(&mut alice, "DELETE FROM inbox");
        assert_eq!(rows(&mut alice), empty);
    }

    /// Passes everything on until nothing is left to do.
    fn run(people: &mut [&mut Client], slots: &mut HashMap<QueueAddress, Vec<u8>>) {
        loop {
            let mut work = Vec::new();
            for client in people.iter_mut() {
                for task in client.slot_tasks().unwrap() {
                    if let Some(offer) = &task.offer {
                        slots.entry(task.slot.clone()).or_insert(offer.clone());
                    }
                    let held = slots.get(&task.slot).map(Vec::as_slice);
                    client.slot_holds(&task, held).unwrap();
                }
                while let Some(envelope) = client.next_to_send(&[]).unwrap() {
                    client.sent(envelope.id).unwrap();
                    assert!(envelope.payload.len() <= 64 * 1024, "too big for a relay");
                    work.push(envelope);
                }
            }
            if work.is_empty() {
                return;
            }
            for envelope in work {
                let queue = envelope.to.queue();
                for client in people.iter_mut() {
                    let event = client.receive(queue, envelope.id, &envelope.payload);
                    assert!(!matches!(event, Ok(Some(Event::Refused(_))) | Err(_)));
                }
            }
        }
    }

    #[test]
    fn a_group_that_was_left_leaves_no_keys_and_no_messages() {
        let client = || Client::open(Store::in_memory().unwrap()).unwrap();
        let (mut alice, mut bob, mut slots) = (client(), client(), HashMap::new());
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        bob.add_relay(&relay).unwrap();
        let empty = rows(&mut bob);
        let chat = bob.accept(&alice.invite(&relay).unwrap(), &relay).unwrap();
        run(&mut [&mut alice, &mut bob], &mut slots);
        let queue = alice.create_group(&relay, "Gita", "Alice").unwrap();
        alice.invite_to_group(queue, &chat).unwrap();
        run(&mut [&mut alice, &mut bob], &mut slots);
        let group = alice.chats().unwrap().pop().unwrap().conversation.unwrap();
        // While waiting to be let in.
        let queue = bob.join_group(&group, "Bob").unwrap();
        bob.delete_chat(queue).unwrap();
        while let Some(envelope) = bob.next_to_send(&[]).unwrap() {
            bob.sent(envelope.id).unwrap();
        }

        // As a member, with a change on its way and a message that came early.
        let queue = alice.chats().unwrap().pop().unwrap().queue;
        alice.invite_to_group(queue, &chat).unwrap();
        run(&mut [&mut alice, &mut bob], &mut slots);
        let queue = bob.join_group(&group, "Bob").unwrap();
        run(&mut [&mut alice, &mut bob], &mut slots);
        bob.send(&group, "ciao").unwrap();
        assert_eq!(bob.slot_tasks().unwrap().len(), 1);
        let sql = "INSERT INTO early (group_id, message) SELECT id, x'00' FROM groups";
        execute(&mut bob, sql);
        bob.delete_chat(queue).unwrap();

        // An invite that nobody answers belongs to the chat it came from.
        let queue = alice.create_group(&relay, "Mare", "Alice").unwrap();
        alice.invite_to_group(queue, &chat).unwrap();
        run(&mut [&mut alice, &mut bob], &mut slots);
        let queue = queue_of(&mut bob, &chat);
        bob.delete_chat(queue).unwrap();
        while let Some(envelope) = bob.next_to_send(&[]).unwrap() {
            bob.sent(envelope.id).unwrap();
        }
        for queue in bob.queues_to_delete().unwrap() {
            bob.queue_deleted(queue.address.queue()).unwrap();
        }
        execute(&mut bob, "DELETE FROM inbox");
        assert_eq!(rows(&mut bob), empty);
    }

    #[test]
    fn a_member_with_a_modified_app_cannot_confuse_the_others() {
        let client = || Client::open(Store::in_memory().unwrap()).unwrap();
        let (mut alice, mut mallory, mut slots) = (client(), client(), HashMap::new());
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let invite = alice.invite(&relay).unwrap();
        let chat = mallory.accept(&invite, &relay).unwrap();
        run(&mut [&mut alice, &mut mallory], &mut slots);
        let queue = alice.create_group(&relay, "Gita", "Alice").unwrap();
        let group = alice.chats().unwrap().pop().unwrap().conversation.unwrap();

        // Brings in someone else, whom Alice has not invited.
        alice.invite_to_group(queue, &chat).unwrap();
        run(&mut [&mut alice, &mut mallory], &mut slots);
        let eve = client().store.transaction(|db| {
            let card = Card {
                name: "Eve".into(),
                destination: Mailbox::new(&relay)?.destination()?,
                owner: None,
            };
            Device::open(db)?.group_key_package(&card)
        });
        let join = Content::GroupJoin(group.clone(), eve.unwrap());
        let send = |db: &Transaction| enqueue(db, &chat, &join).map(drop);
        mallory.store.transaction(send).unwrap();
        let envelope = mallory.next_to_send(&[]).unwrap().unwrap();
        mallory.sent(envelope.id).unwrap();
        let event = alice.receive(envelope.to.queue(), envelope.id, &envelope.payload);
        assert!(matches!(
            event,
            Ok(Some(Event::Refused(Error::WrongIdentity)))
        ));
        assert_eq!(alice.group(queue).unwrap().people.len(), 1);

        // Leaves twice.
        alice.invite_to_group(queue, &chat).unwrap();
        run(&mut [&mut alice, &mut mallory], &mut slots);
        mallory.join_group(&group, "Mallory").unwrap();
        run(&mut [&mut alice, &mut mallory], &mut slots);
        for _ in 0..2 {
            let leave = |db: &Transaction| {
                let membership = Membership::find(db, &group)?.unwrap();
                membership.broadcast(db, &Device::open(db)?, &Content::Closed)
            };
            mallory.store.transaction(leave).unwrap();
        }
        while let Some(envelope) = mallory.next_to_send(&[]).unwrap() {
            mallory.sent(envelope.id).unwrap();
            let queue = envelope.to.queue();
            let event = alice.receive(queue, envelope.id, &envelope.payload);
            assert!(matches!(event, Ok(Some(Event::Group(_)))));
        }
        let left = |message: &Message| matches!(message.content, Content::Note(Note::Left));
        let history = alice.history(&group, 100).unwrap();
        assert_eq!(history.into_iter().filter(left).count(), 1);
    }

    #[test]
    fn a_full_group_still_fits_in_the_relay() {
        let client = || Client::open(Store::in_memory().unwrap()).unwrap();
        let relay = RelayAddress::new([1; 32], &"a".repeat(60)).unwrap();
        let (mut alice, mut slots) = (client(), HashMap::new());
        let queue = alice.create_group(&relay, "Gita", &"é".repeat(60)).unwrap();
        let group = alice.chats().unwrap().pop().unwrap().conversation.unwrap();
        let mut others = Vec::new();
        for _ in 0..MAX_MEMBERS {
            let mut other = client();
            let invite = alice.invite(&relay).unwrap();
            let chat = other.accept(&invite, &relay).unwrap();
            run(&mut [&mut alice, &mut other], &mut slots);
            if others.len() + 1 == MAX_MEMBERS {
                let full = alice.invite_to_group(queue, &chat);
                assert_eq!(full, Err(Error::GroupFull));
                break;
            }
            alice.invite_to_group(queue, &chat).unwrap();
            run(&mut [&mut alice, &mut other], &mut slots);
            other.join_group(&group, &"é".repeat(60)).unwrap();
            // The others stay away, or this test would take minutes.
            run(&mut [&mut alice, &mut other], &mut slots);
            others.push(other);
        }
        let last = others.last_mut().unwrap();
        let queue = queue_of(last, &group);
        assert_eq!(last.group(queue).unwrap().people.len(), MAX_MEMBERS);
        last.send(&group, "eccomi").unwrap();
        run(&mut [&mut alice, last], &mut slots);
        assert_eq!(alice.history(&group, 1).unwrap().len(), 1);
    }

    fn queue_of(client: &mut Client, conversation: &ConversationId) -> QueueId {
        let mut chats = client.chats().unwrap().into_iter();
        let chat = chats.find(|chat| chat.conversation.as_ref() == Some(conversation));
        chat.unwrap().queue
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
            execute(&mut alice, fail);
            let result = alice.receive(queue, envelope.id, &envelope.payload);
            assert!(matches!(result, Err(Error::Storage(_))));

            execute(&mut alice, "DROP TRIGGER fail");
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
