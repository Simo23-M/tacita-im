//! The devices of this person. See ADR 0039.
//!
//! The first one is the identity of the person, and signs for the others. They share a group
//! where they tell each other what the contacts do not say to all of them: which chats there
//! are, what has been read, private names, and the messages from before a device was there.
//!
//! To add one, the first device shows a code. The new one presents itself with it, both show
//! the same digits, and the owner says yes on the first.

use rusqlite::{OptionalExtension as _, params};

use super::groups::{self, Kind, Membership, let_in, new_mailbox};
use super::{
    Client, Event, Origin, acts, calls, circles, company, files, handle, nickname, now, place,
    place::Place, profile, record_by_us, relay_of, relays, timer, trust,
};
use crate::address::{QueueId, RelayAddress};
use crate::content::{Content, MessageId, clean_name};
use crate::delivery::Outbox;
use crate::device::groups::{Change, MAX_DEVICES, Owner};
use crate::device::{ConversationId, Device, Identity};
use crate::hash::sha256;
use crate::invite::LinkCode;
use crate::mailbox::{Destination, Mailbox};
use crate::media::Media;
use crate::store::Transaction;
use crate::sync::{Linking, PastMessage, SharedChat, SharedGroup, Sync};
use crate::{Error, Result};

/// How many devices can wait for a yes. Whoever sees the code could send any number.
const MAX_CANDIDATES: u32 = 3;

/// Old messages travel together up to about this size, in bytes. With one more message, of
/// the largest, they still fit in what a relay accepts.
const TOGETHER: usize = 24 * 1024;

/// One of the devices of this person.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OwnDevice {
    pub identity: Identity,
    pub name: String,
    /// Whether it is the first, which adds and removes the others.
    pub first: bool,
    /// Whether it is the one running this.
    pub this: bool,
}

/// A device that asks to be of this person.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Candidate {
    pub number: i64,
    /// What it says it is called.
    pub name: String,
    /// The digits that it shows. If they differ from those on its screen it is another one.
    pub code: String,
    /// It has had a yes, and is entering.
    pub approved: bool,
}

impl Client {
    /// The devices of this person, the first one first. Empty if there is only this one.
    pub fn devices(&mut self) -> Result<Vec<OwnDevice>> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            let Some(group) = own_group(db)? else {
                return Ok(Vec::new());
            };
            let (me, person) = (device.identity(), device.person());
            let members = device.roster(&group.id)?.members.into_iter();
            let mut devices: Vec<_> = members
                .map(|member| OwnDevice {
                    name: member.card.name,
                    first: member.identity == person,
                    this: member.identity == me,
                    identity: member.identity,
                })
                .collect();
            devices.sort_by_key(|device| !device.first);
            Ok(match devices.len() {
                1 => Vec::new(),
                _ => devices,
            })
        })
    }

    /// The identity of this person, which is that of their first device: what the others
    /// see and compare.
    pub fn person(&mut self) -> Result<Identity> {
        self.store.transaction(|db| Ok(Device::open(db)?.person()))
    }

    /// Every device that reads this chat, of this person and of the other, with whether it is
    /// of the other. Empty while it is only between two devices.
    pub fn readers(&mut self, chat: &ConversationId) -> Result<Vec<(Identity, bool)>> {
        self.store.transaction(|db| {
            let Some(circle) = circles::ready(db, chat)? else {
                return Ok(Vec::new());
            };
            let device = Device::open(db)?;
            let us = device.person();
            let members = device.roster(&circle.id)?.members.into_iter();
            let readers = members.map(|it| {
                let theirs = *it.person() != us;
                (it.identity, theirs)
            });
            Ok(readers.collect())
        })
    }

    /// A code with which another device can ask to be of this person, until
    /// [`Client::stop_linking`]. Only the first device can do it.
    pub fn start_linking(&mut self, relay: &RelayAddress) -> Result<LinkCode> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            if device.owner().is_some() {
                return Err(Error::NotFirst);
            }
            if company::is_ours(db)? {
                return Err(Error::NoCompanies);
            }
            // The devices must meet on the relay where they already are, if any.
            let relay = match own_group(db)? {
                Some(group) => {
                    if device.roster(&group.id)?.members.len() >= MAX_DEVICES {
                        return Err(Error::TooManyDevices);
                    }
                    group.relay().clone()
                }
                None => relay.clone(),
            };
            let mailbox = match link_mailbox(db)? {
                Some(mailbox) if *mailbox.address().relay() == relay => mailbox,
                old => {
                    if let Some(old) = old {
                        close(db, old)?;
                    }
                    let mailbox = Mailbox::new(&relay)?;
                    mailbox.save(db)?;
                    relays::used(db, &relay)?;
                    let sql = "INSERT INTO linking (mailbox) VALUES (?1)";
                    let queue = mailbox.address().queue().to_bytes();
                    db.sql.execute(sql, [queue])?;
                    mailbox
                }
            };
            Ok(LinkCode {
                destination: mailbox.destination()?,
                person: device.identity(),
            })
        })
    }

    /// The code is no longer on the screen, and stops working. Who has had a yes can still
    /// enter.
    pub fn stop_linking(&mut self) -> Result<()> {
        self.store.transaction(|db| {
            db.sql
                .execute("DELETE FROM candidates WHERE NOT approved", [])?;
            close_if_unused(db)
        })
    }

    /// The devices that ask to be of this person.
    pub fn candidates(&mut self) -> Result<Vec<Candidate>> {
        self.store.transaction(|db| {
            let person = Device::open(db)?.identity();
            let sql = "SELECT number, name, identity, approved FROM candidates ORDER BY number";
            db.sql
                .prepare(sql)?
                .query_map([], |row| {
                    let identity: Vec<u8> = row.get(2)?;
                    Ok((row.get(0)?, row.get(1)?, identity, row.get(3)?))
                })?
                .map(|row| {
                    let (number, name, identity, approved) = row?;
                    Ok(Candidate {
                        number,
                        name,
                        code: digits(&person, &Identity::from_bytes(&identity))?,
                        approved,
                    })
                })
                .collect()
        })
    }

    /// The owner has compared the digits, and wants this device among theirs. `own_name` is
    /// what to call the one running this, if it has no name yet.
    pub fn approve(&mut self, candidate: i64, own_name: &str) -> Result<()> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            if device.owner().is_some() {
                return Err(Error::NotFirst);
            }
            let sql = "SELECT identity, destination FROM candidates WHERE number = ?1";
            let row = db.sql.query_row(sql, [candidate], |row| {
                Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, String>(1)?))
            });
            let (identity, to) = row.optional()?.ok_or(Error::UnknownConversation)?;
            let to: Destination = to.parse().map_err(|_| Error::Damaged)?;
            let group = match own_group(db)? {
                Some(group) => group.id,
                None => create(db, &device, to.address().relay(), own_name)?,
            };
            let owner = device.vouch_for(&Identity::from_bytes(&identity))?;
            let answer = Linking::Approved(owner.signature, group);
            Outbox::new(db).push(&to, &answer.encode())?;
            let sql = "UPDATE candidates SET approved = 1 WHERE number = ?1";
            db.sql.execute(sql, [candidate])?;
            Ok(())
        })
    }

    /// The owner does not know this device. It is not told.
    pub fn refuse(&mut self, candidate: i64) -> Result<()> {
        self.store.transaction(|db| {
            let sql = "DELETE FROM candidates WHERE number = ?1 AND NOT approved";
            db.sql.execute(sql, [candidate])?;
            Ok(())
        })
    }

    /// Asks to be a device of whoever shows this code. Only possible while there are no
    /// chats here. Returns the digits to compare.
    pub fn link_to(&mut self, code: &LinkCode, name: &str) -> Result<String> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            if let Some((mailbox, ..)) = asked(db)?
                && !is_entering(db)?
            {
                // Another code, or the same again.
                db.sql.execute("DELETE FROM joining", [])?;
                mailbox.retire(db)?;
            }
            if !is_unused(db)? {
                return Err(Error::InUseAlready);
            }
            let relay = code.destination.address().relay();
            let mailbox = Mailbox::new(relay)?;
            mailbox.save(db)?;
            relays::used(db, relay)?;
            let name = clean_name(name);
            let sql = "INSERT INTO joining (mailbox, destination, person, name)
                       VALUES (?1, ?2, ?3, ?4)";
            db.sql.execute(
                sql,
                params![
                    mailbox.address().queue().to_bytes(),
                    code.destination.to_string(),
                    code.person.as_bytes(),
                    name
                ],
            )?;
            let hello = Linking::Hello(device.identity(), mailbox.destination()?, name);
            Outbox::new(db).push(&code.destination, &hello.encode())?;
            digits(&code.person, &device.identity())
        })
    }

    /// The digits to compare, while this device waits to be let in.
    pub fn link_digits(&mut self) -> Result<Option<String>> {
        self.store.transaction(|db| {
            let me = Device::open(db)?.identity();
            let asked = asked(db)?;
            asked
                .map(|(_, _, person, _)| digits(&person, &me))
                .transpose()
        })
    }

    /// Changes one's mind after [`Client::link_to`]. Fails if the first device has already
    /// said yes.
    pub fn cancel_link(&mut self) -> Result<()> {
        self.store.transaction(|db| {
            if is_entering(db)? {
                return Err(Error::InUseAlready);
            }
            if let Some((mailbox, ..)) = asked(db)? {
                db.sql.execute("DELETE FROM joining", [])?;
                mailbox.retire(db)?;
            }
            Ok(())
        })
    }

    /// Takes a device out of every chat. When it finds out, it must delete everything: see
    /// [`Client::is_unlinked`]. Only the first device can do it, to the others.
    pub fn unlink(&mut self, other: &Identity) -> Result<()> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            if device.owner().is_some() || *other == device.identity() {
                return Err(Error::NotFirst);
            }
            note_former(db, other)?;
            let sql = "SELECT groups.id FROM groups
                       LEFT JOIN conversations ON conversations.id = coalesce(contact, groups.id)
                       WHERE inviter IS NULL AND NOT coalesce(closed, 0) ORDER BY kind DESC";
            for id in ids(db, sql)? {
                if let Some(group) = Membership::with_id(db, &id)?
                    && device.roster(&id)?.member(other).is_some()
                {
                    group.change(db, &device, &Change::RemoveDevice(other.clone()))?;
                }
            }
            Ok(())
        })
    }

    /// Whether the first device has removed this one. Nothing here should remain.
    pub fn is_unlinked(&mut self) -> Result<bool> {
        self.store.transaction(|db| match own_group(db)? {
            Some(group) => Ok(!Device::open(db)?.is_member(&group.id)?),
            None => Ok(false),
        })
    }
}

/// Whether this device can still become one of someone else: it has no chats, except from a
/// copy, and says to be nobody.
pub(super) fn is_unused(db: &Transaction) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM mailboxes WHERE restored IS NULL)";
    let receives: bool = db.sql.query_row(sql, [], |row| row.get(0))?;
    Ok(!receives && Device::open(db)?.owner().is_none() && !company::is_ours(db)?)
}

/// The same on both devices only if nobody is in between. Whoever would want to pass for
/// the other does not know which digits it is showing.
fn digits(person: &Identity, new: &Identity) -> Result<String> {
    let label = b"tacita link v1";
    let hash = sha256(&[label, person.as_bytes(), new.as_bytes()].concat())?;
    let number = u64::from_be_bytes(*hash.first_chunk().expect("a hash is longer")) % 100_000_000;
    Ok(format!("{:04} {:04}", number / 10_000, number % 10_000))
}

/// The group of the devices of this person, once this one is in it.
pub(super) fn own_group(db: &Transaction) -> Result<Option<Membership>> {
    let sql = "SELECT id FROM groups WHERE kind = 2 AND inviter IS NULL";
    let id = db.sql.query_row(sql, [], |row| row.get(0)).optional()?;
    match id.map(ConversationId::from_bytes) {
        Some(id) => Membership::with_id(db, &id),
        None => Ok(None),
    }
}

/// Whether this person has other devices now.
pub(super) fn has_others(db: &Transaction, device: &Device) -> Result<bool> {
    match own_group(db)? {
        Some(group) => {
            Ok(device.is_member(&group.id)? && device.roster(&group.id)?.members.len() > 1)
        }
        None => Ok(false),
    }
}

/// Tells the other devices of this person, if there are any.
pub(super) fn tell(db: &Transaction, sync: &Sync) -> Result<()> {
    let Some(group) = own_group(db)? else {
        return Ok(());
    };
    let device = Device::open(db)?;
    if has_others(db, &device)? {
        group.broadcast_bytes(db, &device, &sync.encode())?;
        group.renew_if_due(db, &device)?;
    }
    Ok(())
}

fn create(
    db: &Transaction,
    device: &Device,
    relay: &RelayAddress,
    name: &str,
) -> Result<ConversationId> {
    let (mailbox, mut card) = new_mailbox(db, device, relay, "")?;
    card.name = clean_name(name);
    let id = device.create_pair(&card)?;
    let sql = "INSERT INTO groups (id, mailbox, name, kind) VALUES (?1, ?2, '', ?3)";
    let queue = mailbox.address().queue().to_bytes();
    let params = params![id.as_bytes(), queue, Kind::Own.number()];
    db.sql.execute(sql, params)?;
    Ok(id)
}

fn link_mailbox(db: &Transaction) -> Result<Option<Mailbox>> {
    let sql = "SELECT mailbox FROM linking";
    let queue = db.sql.query_row(sql, [], |row| row.get(0)).optional()?;
    match queue {
        Some(queue) => Mailbox::load(db, QueueId::from_bytes(queue)),
        None => Ok(None),
    }
}

fn close(db: &Transaction, mailbox: Mailbox) -> Result<()> {
    db.sql.execute("DELETE FROM linking", [])?;
    db.sql.execute("DELETE FROM candidates", [])?;
    mailbox.retire(db)
}

fn close_if_unused(db: &Transaction) -> Result<()> {
    let sql = "SELECT EXISTS (SELECT 1 FROM candidates WHERE approved)";
    let needed: bool = db.sql.query_row(sql, [], |row| row.get(0))?;
    match link_mailbox(db)? {
        Some(mailbox) if !needed => close(db, mailbox),
        _ => Ok(()),
    }
}

/// Whom this device has asked: where it waits, where to answer, who they are, its own name.
type Asked = (Mailbox, Destination, Identity, String);

fn asked(db: &Transaction) -> Result<Option<Asked>> {
    let sql = "SELECT mailbox, destination, person, name FROM joining";
    let row = db.sql.query_row(sql, [], |row| {
        let person: Vec<u8> = row.get(2)?;
        Ok((
            QueueId::from_bytes(row.get(0)?),
            row.get::<_, String>(1)?,
            Identity::from_bytes(&person),
            row.get(3)?,
        ))
    });
    let Some((queue, to, person, name)) = row.optional()? else {
        return Ok(None);
    };
    let mailbox = Mailbox::load(db, queue)?.ok_or(Error::Damaged)?;
    let to = to.parse().map_err(|_| Error::Damaged)?;
    Ok(Some((mailbox, to, person, name)))
}

/// Whether the first device has said yes to this one.
fn is_entering(db: &Transaction) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM groups WHERE kind = 2)";
    Ok(db.sql.query_row(sql, [], |row| row.get(0))?)
}

/// Something about linking has arrived. `None` if this is not a mailbox for that.
pub(super) fn receive(
    db: &Transaction,
    device: &Device,
    mailbox: &Mailbox,
    message: &[u8],
) -> Result<Option<Option<Event>>> {
    let queue = mailbox.address().queue();
    let is = |mailbox: &Mailbox| mailbox.address().queue() == queue;
    if link_mailbox(db)?.as_ref().is_some_and(is) {
        return match Linking::decode(message)? {
            Linking::Hello(identity, to, name) => hello(db, device, mailbox, &identity, &to, &name),
            Linking::Key(key_package) => key(db, device, key_package),
            Linking::Approved(..) => Err(Error::Rejected),
        }
        .map(Some);
    }
    let Some((_, to, person, name)) = asked(db)?.filter(|(mailbox, ..)| is(mailbox)) else {
        return Ok(None);
    };
    let Linking::Approved(signature, group) = Linking::decode(message)? else {
        return Err(Error::Rejected);
    };
    // From here on this device speaks for them, so it has to be their signature.
    device.set_owner(&Owner {
        person: person.clone(),
        signature,
    })?;
    let device = Device::open(db)?;
    let mut card = groups::card(&device, mailbox, "")?;
    card.name = name;
    let key_package = let_in(
        db,
        &device,
        &group,
        (mailbox, &card),
        &person,
        Kind::Own,
        None,
    )?;
    Outbox::new(db).push(&to, &Linking::Key(key_package).encode())?;
    Ok(Some(Some(Event::Synced)))
}

fn hello(
    db: &Transaction,
    device: &Device,
    mailbox: &Mailbox,
    identity: &Identity,
    to: &Destination,
    name: &str,
) -> Result<Option<Event>> {
    super::ensure_same_relay(mailbox.address().relay(), to)?;
    if *identity == device.identity() {
        return Err(Error::Rejected);
    }
    let count = |row: &rusqlite::Row| row.get::<_, u32>(0);
    let sql = "SELECT count(*) FROM candidates";
    if db.sql.query_row(sql, [], count)? >= MAX_CANDIDATES {
        return Ok(Some(Event::Refused(Error::TooMany)));
    }
    let sql = "INSERT OR IGNORE INTO candidates (identity, name, destination) VALUES (?1, ?2, ?3)";
    let params = params![identity.as_bytes(), clean_name(name), to.to_string()];
    db.sql.execute(sql, params)?;
    Ok(Some(Event::Synced))
}

/// A device that has had a yes can now be let into the group of this person.
fn key(db: &Transaction, device: &Device, key_package: Vec<u8>) -> Result<Option<Event>> {
    let member = device.read_group_key_package(&key_package)?;
    let sql = "DELETE FROM candidates WHERE identity = ?1 AND approved";
    let approved = db.sql.execute(sql, [member.identity.as_bytes()])? > 0;
    if !approved || *member.person() != device.person() {
        return Err(Error::Rejected);
    }
    let group = own_group(db)?.ok_or(Error::Damaged)?;
    group.add(db, device, key_package)?;
    close_if_unused(db)?;
    Ok(Some(Event::Synced))
}

/// This device is now in the group of its person.
pub(super) fn entered(db: &Transaction) -> Result<()> {
    db.sql.execute("DELETE FROM joining", [])?;
    Ok(())
}

/// Tells everything to a device that has just been let in. Those that know already lose
/// nothing by hearing it again.
pub(super) fn welcome(db: &Transaction, device: &Device) -> Result<()> {
    share_profile(db)?;
    nickname::share(db)?;
    let sql = "SELECT id FROM conversations
               WHERE peer_identity IS NOT NULL AND NOT closed ORDER BY rowid";
    for chat in ids(db, sql)? {
        circles::start(db, device, &chat)?;
    }
    let sql = "SELECT groups.id FROM groups JOIN conversations USING (id)
               WHERE kind = 0 AND inviter IS NULL AND NOT closed ORDER BY conversations.rowid";
    for group in ids(db, sql)? {
        share_group(db, &group)?;
    }
    Ok(())
}

pub(super) fn ids(db: &Transaction, sql: &str) -> Result<Vec<ConversationId>> {
    let mut statement = db.sql.prepare(sql)?;
    let ids = statement.query_map([], |row| row.get(0).map(ConversationId::from_bytes))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn share_profile(db: &Transaction) -> Result<()> {
    let own = profile::load(db)?;
    tell(db, &Sync::Profile(own.name, own.picture, own.receipts))
}

/// Tells the others about a chat, unless it is still between two devices.
pub(super) fn share_chat(db: &Transaction, device: &Device, chat: &ConversationId) -> Result<()> {
    if !has_others(db, device)? {
        return Ok(());
    }
    let Some(circle) = circles::id(db, chat)? else {
        return Ok(());
    };
    let sql = "SELECT name, own_name, peer_name, company, believed,
                      peer_identity IN (SELECT identity FROM verified)
               FROM conversations JOIN mailboxes ON mailbox = queue WHERE id = ?1";
    let (person, relay) = (circles::peer(db, chat)?, relay_of(db, chat)?);
    let shared = db.sql.query_row(sql, [chat.as_bytes()], |row| {
        let company: Option<String> = row.get(3)?;
        let believed = row.get(4)?;
        Ok(SharedChat {
            id: chat.clone(),
            person,
            circle,
            relay,
            name: row.get(0)?,
            own_name: row.get(1)?,
            peer_name: row.get(2)?,
            verified: row.get(5)?,
            company: company.map(|domain| (domain, believed)),
        })
    })?;
    tell(db, &Sync::Chat(shared))?;
    if let Some(lasting) = timer::of(db, chat)? {
        tell(db, &Sync::Lasting(chat.clone(), lasting.get()))?;
    }
    share_choices(db, chat)?;
    if let Some(picture) = profile::picture(db, chat)? {
        // It has no id, because nobody answers a picture.
        let nothing = MessageId::from_bytes([0; 16]);
        tell(
            db,
            &Sync::Told(chat.clone(), nothing, Content::Picture(picture)),
        )?;
    }
    Ok(())
}

pub(super) fn share_group(db: &Transaction, group: &ConversationId) -> Result<()> {
    let sql = "SELECT groups.name, mailboxes.name, own_name FROM groups
               JOIN mailboxes ON mailbox = queue WHERE id = ?1";
    let relay = relay_of(db, group)?;
    let shared = db.sql.query_row(sql, [group.as_bytes()], |row| {
        Ok(SharedGroup {
            id: group.clone(),
            relay,
            title: row.get(0)?,
            name: row.get(1)?,
            own_name: row.get(2)?,
        })
    })?;
    tell(db, &Sync::Group(shared))?;
    share_choices(db, group)
}

/// What this person has chosen for a chat, if it is not the usual.
fn share_choices(db: &Transaction, chat: &ConversationId) -> Result<()> {
    let sql = "SELECT muted, place FROM mailboxes WHERE queue = ?1";
    let queue = super::queue_of(db, chat)?.to_bytes();
    let row = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?));
    let (muted, place): (u64, u8) = db.sql.query_row(sql, [queue], row)?;
    if muted > now() {
        tell(db, &Sync::Muted(chat.clone(), muted))?;
    }
    match Place::read(place).map_err(|_| Error::Damaged)? {
        Place::Listed => Ok(()),
        place => tell(db, &Sync::Placed(chat.clone(), place)),
    }
}

/// Sends the messages of a chat to a device that has just been let into it. Of their files
/// only what the relay still has can be fetched.
pub(super) fn send_past(db: &Transaction, chat: &ConversationId, to: &Identity) -> Result<()> {
    let sql = "SELECT outgoing, sender, note, arrived, time, id, content FROM messages
               LEFT JOIN files ON message = number
               WHERE conversation = ?1 AND state IS NOT 0 ORDER BY number DESC";
    let mut statement = db.sql.prepare(sql)?;
    let mut rows = statement.query([chat.as_bytes()])?;
    let send = |messages| tell(db, &Sync::Past(to.clone(), chat.clone(), messages));
    let (mut together, mut size) = (Vec::new(), 0);
    while let Some(row) = rows.next()? {
        let mut message = PastMessage::load(row)?;
        let content = Content::decode(&message.content).map_err(|_| Error::Damaged)?;
        message.content = content.spent().without_erase().encode();
        if size > 0 && size + message.len() > TOGETHER {
            send(std::mem::take(&mut together))?;
            size = 0;
        }
        size += message.len();
        together.push(message);
    }
    if !together.is_empty() {
        send(together)?;
    }
    acts::send_past(db, chat, to)
}

/// Another device of this person has said something.
pub(super) fn told(db: &Transaction, device: &Device, message: &[u8]) -> Result<Option<Event>> {
    let synced = Ok(Some(Event::Synced));
    match Sync::decode(message)? {
        Sync::Chat(chat) => {
            adopt_chat(db, device, &chat)?;
            synced
        }
        Sync::Group(group) => {
            adopt_group(db, device, &group)?;
            synced
        }
        Sync::Enter(id, key_package) => {
            enter(db, device, &id, &key_package)?;
            synced
        }
        Sync::Past(to, chat, messages) => {
            if to == device.identity() && exists(db, &chat)? {
                adopt_past(db, &chat, messages)?;
            }
            synced
        }
        Sync::Acts(to, chat, acts) => {
            if to == device.identity() && exists(db, &chat)? {
                acts::adopt_past(db, &chat, &acts)?;
            }
            synced
        }
        Sync::Profile(name, picture, receipts) => {
            profile::adopt_all(db, &name, &picture, receipts)?;
            synced
        }
        Sync::Verified(person, verified) => {
            trust::note_verified(db, &person, verified)?;
            synced
        }
        Sync::Nickname(shared) => {
            nickname::adopt(db, shared)?;
            synced
        }
        // The rest is about a chat. If it is not here any more, neither is the reason.
        sync => told_about_chat(db, device, sync),
    }
}

fn told_about_chat(db: &Transaction, device: &Device, sync: Sync) -> Result<Option<Event>> {
    let (Sync::Told(chat, ..)
    | Sync::Said(chat, ..)
    | Sync::Read(chat, _)
    | Sync::Name(chat, _)
    | Sync::OwnName(chat, _)
    | Sync::Deleted(chat)
    | Sync::Blocked(chat)
    | Sync::Opened(chat, _)
    | Sync::Answered(chat, _)
    | Sync::Called(chat, ..)
    | Sync::Dropped(chat, _)
    | Sync::Removed(chat, _)
    | Sync::Muted(chat, _)
    | Sync::Lasting(chat, _)
    | Sync::Placed(chat, _)) = &sync
    else {
        return Err(Error::Rejected);
    };
    let chat = chat.clone();
    if !exists(db, &chat)? {
        return Ok(None);
    }
    let queue = |db| super::queue_of(db, &chat);
    let synced = Some(Event::Synced);
    Ok(match sync {
        Sync::Told(_, id, content) => {
            let relay = relay_of(db, &chat)?;
            handle(db, device, &chat, &relay, Origin::Told, content, id)?
        }
        Sync::Said(_, id, content) => record_by_us(db, &chat, content, id)?,
        Sync::Name(_, name) => {
            let sql = "UPDATE mailboxes SET name = ?2 WHERE queue = ?1";
            db.sql.execute(sql, params![queue(db)?.to_bytes(), name])?;
            synced
        }
        Sync::OwnName(_, name) => {
            profile::adopt_own_name(db, queue(db)?, &name)?;
            synced
        }
        Sync::Muted(_, until) => {
            super::set_muted(db, queue(db)?, until)?;
            synced
        }
        Sync::Placed(_, place) => {
            place::set(db, queue(db)?, place)?;
            synced
        }
        Sync::Lasting(_, seconds) => {
            timer::set(db, &chat, seconds.min(timer::MAX_LASTING))?;
            synced
        }
        Sync::Deleted(_) => {
            super::delete(db, device, queue(db)?, super::Told::Already)?;
            synced
        }
        Sync::Blocked(_) => {
            trust::shut(db, &chat, super::Told::Already)?;
            synced
        }
        sync => about_message(db, &chat, sync)?,
    })
}

/// How many words about messages that are not here to keep. Of some the message will never
/// come, for example because it was deleted here.
const MAX_EARLY: u32 = 500;

fn about_message(db: &Transaction, chat: &ConversationId, sync: Sync) -> Result<Option<Event>> {
    let (Sync::Read(_, id)
    | Sync::Opened(_, id)
    | Sync::Answered(_, id)
    | Sync::Called(_, id, _)
    | Sync::Dropped(_, id)
    | Sync::Removed(_, id)) = sync
    else {
        return Err(Error::Rejected);
    };
    let Some(number) = super::number_of(db, chat, id)? else {
        let sql = "INSERT INTO foretold (message, sync) VALUES (?1, ?2)";
        db.sql.execute(sql, params![id.to_bytes(), sync.encode()])?;
        let sql = "DELETE FROM foretold WHERE number <= (SELECT max(number) FROM foretold) - ?1";
        db.sql.execute(sql, [MAX_EARLY])?;
        return Ok(None);
    };
    Ok(Some(match sync {
        Sync::Read(..) => {
            let sql = "UPDATE mailboxes SET seen = max(seen, ?2) WHERE queue = ?1";
            let queue = super::queue_of(db, chat)?;
            db.sql.execute(sql, params![queue.to_bytes(), number])?;
            timer::start(db, chat)?;
            super::forget_revised(db, chat, number)?;
            Event::Seen(chat.clone())
        }
        Sync::Opened(..) => {
            files::opened_elsewhere(db, number)?;
            Event::Synced
        }
        Sync::Removed(..) => {
            acts::remove(db, number)?;
            Event::Changed(chat.clone())
        }
        sync => {
            match sync {
                Sync::Called(.., outcome) => calls::went(db, number, outcome)?,
                Sync::Dropped(..) => calls::drop_record(db, number)?,
                _ => {}
            }
            Event::CallElsewhere(chat.clone(), number)
        }
    }))
}

/// A message has arrived, or a call: applies what the other devices of this person had
/// already said about it. Returns whether they have taken care of the call.
pub(super) fn catch_up(db: &Transaction, chat: &ConversationId, id: MessageId) -> Result<bool> {
    let sql = "SELECT sync FROM foretold WHERE message = ?1 ORDER BY number";
    let early: Vec<Vec<u8>> = db
        .sql
        .prepare(sql)?
        .query_map([id.to_bytes()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if early.is_empty() {
        return Ok(false);
    }
    let sql = "DELETE FROM foretold WHERE message = ?1";
    db.sql.execute(sql, [id.to_bytes()])?;
    let mut taken = false;
    for sync in early {
        let event = about_message(db, chat, Sync::decode(&sync)?)?;
        taken |= matches!(event, Some(Event::CallElsewhere(..)));
    }
    Ok(taken)
}

fn exists(db: &Transaction, chat: &ConversationId) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM conversations WHERE id = ?1)";
    Ok(db.sql.query_row(sql, [chat.as_bytes()], |row| row.get(0))?)
}

fn adopt_chat(db: &Transaction, device: &Device, chat: &SharedChat) -> Result<()> {
    let person = device.person();
    if exists(db, &chat.id)? {
        let sql = "UPDATE conversations SET peer_identity = ?2 WHERE id = ?1";
        let params = params![chat.id.as_bytes(), chat.person.as_bytes()];
        db.sql.execute(sql, params)?;
        if circles::id(db, &chat.id)?.as_ref() == Some(&chat.circle)
            || circles::ready(db, &chat.id)?.is_some()
        {
            return Ok(());
        }
        // It lost against the one offered by the other side.
        circles::forget(db, device, &chat.id)?;
        let key_package = circles::wait(db, device, &chat.id, &chat.circle, &chat.relay, &person)?;
        return tell(db, &Sync::Enter(chat.circle.clone(), key_package));
    }
    let (mailbox, card) = new_mailbox(db, device, &chat.relay, "")?;
    let queue = mailbox.address().queue().to_bytes();
    let sql = "UPDATE mailboxes SET name = ?2, own_name = ?3 WHERE queue = ?1";
    db.sql
        .execute(sql, params![queue, chat.name, chat.own_name])?;
    let (domain, believed) = chat.company.clone().unzip();
    let sql = "INSERT INTO conversations (id, mailbox, peer_identity, peer_name, company, believed, began)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
    db.sql.execute(
        sql,
        params![
            chat.id.as_bytes(),
            queue,
            chat.person.as_bytes(),
            clean_name(&chat.peer_name),
            domain,
            believed.unwrap_or(0),
            now()
        ],
    )?;
    if chat.verified {
        trust::note_verified(db, &chat.person, true)?;
    }
    let key_package = let_in(
        db,
        device,
        &chat.circle,
        (&mailbox, &card),
        &person,
        Kind::Pair,
        Some(&chat.id),
    )?;
    tell(db, &Sync::Enter(chat.circle.clone(), key_package))
}

fn adopt_group(db: &Transaction, device: &Device, group: &SharedGroup) -> Result<()> {
    if groups::is_known(db, &group.id)? {
        return Ok(());
    }
    let (mailbox, card) = new_mailbox(db, device, &group.relay, &group.own_name)?;
    let queue = mailbox.address().queue().to_bytes();
    let sql = "UPDATE mailboxes SET name = ?2 WHERE queue = ?1";
    db.sql.execute(sql, params![queue, group.name])?;
    let (place, person) = ((&mailbox, &card), device.person());
    let key_package = let_in(db, device, &group.id, place, &person, Kind::Group, None)?;
    let sql = "UPDATE groups SET name = ?2 WHERE id = ?1";
    let id = group.id.as_bytes();
    db.sql.execute(sql, params![id, clean_name(&group.title)])?;
    // Old messages can arrive before the members let this device in.
    let sql = "INSERT INTO conversations (id, mailbox) VALUES (?1, ?2)";
    db.sql.execute(sql, params![id, queue])?;
    tell(db, &Sync::Enter(group.id.clone(), key_package))
}

/// Another device of this person wants to be let into a group.
fn enter(
    db: &Transaction,
    device: &Device,
    group: &ConversationId,
    key_package: &[u8],
) -> Result<()> {
    let member = device.read_group_key_package(key_package)?;
    if *member.person() != device.person() || member.identity == device.identity() {
        return Err(Error::Rejected);
    }
    let sql = "INSERT OR REPLACE INTO spare_keys (group_id, identity, key_package)
               VALUES (?1, ?2, ?3)";
    let identity = member.identity.as_bytes();
    db.sql
        .execute(sql, params![group.as_bytes(), identity, key_package])?;
    match Membership::with_id(db, group)? {
        Some(group) => group.settle(db, device),
        // It is used as soon as this device is in it.
        None => Ok(()),
    }
}

/// The key packages with which to let the other devices of this person into a group.
pub(super) fn spare_keys(
    db: &Transaction,
    device: &Device,
    group: &ConversationId,
) -> Result<Vec<Vec<u8>>> {
    let Some(own) = own_group(db)? else {
        return Ok(Vec::new());
    };
    let sql = "DELETE FROM spare_keys WHERE group_id = ?1 RETURNING identity, key_package";
    let keys = db
        .sql
        .prepare(sql)?
        .query_map([group.as_bytes()], |row| {
            Ok((row.get::<_, Vec<u8>>(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mine = device.roster(&own.id)?;
    let still = |identity: &[u8]| mine.member(&Identity::from_bytes(identity)).is_some();
    Ok(keys
        .into_iter()
        .filter(|(identity, _)| still(identity))
        .map(|(_, key_package)| key_package)
        .collect())
}

/// Adds messages before those already here, from the newest.
fn adopt_past(db: &Transaction, chat: &ConversationId, messages: Vec<PastMessage>) -> Result<()> {
    for message in messages {
        adopt_message(db, chat, message)?;
    }
    Ok(())
}

/// Adds one, and returns its number and its file. `None` if it is there already, or cannot be
/// read.
pub(super) fn adopt_message(
    db: &Transaction,
    chat: &ConversationId,
    message: PastMessage,
) -> Result<Option<(i64, Option<Media>)>> {
    // From a later version, perhaps.
    let Ok(content) = Content::decode(&message.content) else {
        return Ok(None);
    };
    if let Some(id) = message.id
        && super::number_of(db, chat, id)?.is_some()
    {
        return Ok(None);
    }
    // Nobody knows here when it was read. Whoever does still has it.
    let (lasting, expires) = timer::columns(&content, true, message.time);
    let sql = "UPDATE numbering SET first = first - 1 RETURNING first";
    let number: i64 = db.sql.query_row(sql, [], |row| row.get(0))?;
    let sql = "INSERT INTO messages (number, conversation, outgoing, sender, note, arrived,
                                     time, id, content, lasting, expires, delivered)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1)";
    db.sql.execute(
        sql,
        params![
            number,
            chat.as_bytes(),
            message.outgoing,
            message.sender.as_ref().map(Identity::as_bytes),
            message.note,
            message.arrived,
            message.time,
            message.id.map(MessageId::to_bytes),
            content.encode(),
            lasting,
            expires
        ],
    )?;
    let sql = "UPDATE mailboxes SET seen = max(seen, ?2) WHERE queue = ?1";
    let queue = super::queue_of(db, chat)?.to_bytes();
    db.sql.execute(sql, params![queue, number])?;
    let media = content.media().cloned();
    if let Some(media) = &media {
        files::past(db, number, media)?;
    }
    Ok(Some((number, media)))
}

/// Someone has removed one of their devices: what was signed for it no longer counts.
pub(super) fn note_former(db: &Transaction, device: &Identity) -> Result<()> {
    let sql = "INSERT OR IGNORE INTO former_devices (identity) VALUES (?1)";
    db.sql.execute(sql, [device.as_bytes()])?;
    Ok(())
}

/// The other side of a chat says whose device it is.
pub(super) fn owned(
    db: &Transaction,
    device: &Device,
    chat: &ConversationId,
    owner: &Owner,
) -> Result<()> {
    let peer = device.peer(chat)?;
    owner.check(&peer)?;
    let sql = "SELECT EXISTS (SELECT 1 FROM former_devices WHERE identity = ?1)";
    let former: bool = db.sql.query_row(sql, [peer.as_bytes()], |row| row.get(0))?;
    if former || owner.person == device.person() {
        return Err(Error::Rejected);
    }
    let sql = "UPDATE conversations SET peer_identity = ?2 WHERE id = ?1";
    db.sql
        .execute(sql, params![chat.as_bytes(), owner.person.as_bytes()])?;
    share_chat(db, device, chat)
}
