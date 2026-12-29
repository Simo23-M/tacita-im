//! What an app can do with groups. See ADR 0022.
//!
//! People join only by accepting an invite, which travels in the chat they already have
//! with a member. A change to a group waits in the table `changes` until it is this
//! device's turn; then it goes into a slot on the relay, and only if it got there first
//! is it applied and sent to the others.

use std::time::Duration;

use rusqlite::{OptionalExtension as _, Row, params};

use super::{
    Author, Client, Event, Queued, calls, company, destination, enqueue, ensure_same_relay, keep,
    now, profile, record, relays, set_id,
};
use crate::address::{QueueAddress, QueueId, RelayAddress};
use crate::content::{Content, MessageId, Note, clean_name};
use crate::delivery::Outbox;
use crate::device::groups::{Card, Change, Incoming, MAX_MEMBERS, Roster};
use crate::device::{ConversationId, Device, Identity};
use crate::mailbox::{Destination, Mailbox};
use crate::store::Transaction;
use crate::{Error, Result};

/// How often a member that writes also changes its keys. See ADR 0018 for the reason.
const RENEW_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Messages kept for each group until the change that comes before them. Without a limit
/// a former member could fill the disk.
const MAX_EARLY: u32 = 64;

/// Someone who is or was in a group.
#[derive(Clone, PartialEq, Eq)]
pub struct Person {
    pub identity: Identity,
    /// How they introduce themselves. Two people can choose the same name.
    pub name: String,
    /// What the chat with them is called on this device, maybe nothing. `None` for
    /// strangers.
    pub known_as: Option<String>,
    /// Whether this device's owner has compared the codes with them.
    pub verified: bool,
    pub member: bool,
    pub admin: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    /// Whether members who are not administrators can add people.
    pub open: bool,
    /// Those who left are included.
    pub people: Vec<Person>,
    /// The chats of those invited from this device who have not accepted yet.
    pub invited: Vec<QueueId>,
    /// Whether changes made here have not reached the relay yet.
    pub changing: bool,
}

/// Something to do with a slot of the relay.
#[derive(Clone, PartialEq, Eq)]
pub struct SlotTask {
    /// The group, as in [`Chat::queue`](super::Chat::queue).
    pub group: QueueId,
    pub slot: QueueAddress,
    /// What to write there if it is empty. `None` to only read it.
    pub offer: Option<Vec<u8>>,
}

impl Client {
    /// Creates a group whose only member and administrator is this device.
    pub fn create_group(
        &mut self,
        relay: &RelayAddress,
        name: &str,
        own_name: &str,
    ) -> Result<QueueId> {
        self.store.transaction(|db| {
            if company::is_ours(db)? {
                return Err(Error::NoCompanies);
            }
            let device = Device::open(db)?;
            let (mailbox, card) = new_mailbox(db, relay, own_name)?;
            let id = device.create_group(name, &card)?;
            let queue = mailbox.address().queue();
            let sql = "INSERT INTO groups (id, mailbox, name) VALUES (?1, ?2, '')";
            db.sql
                .execute(sql, params![id.as_bytes(), queue.to_bytes()])?;
            let group = Membership::enter(db, &device, id, mailbox)?;
            record(db, &group.id, Author::Me, &Content::Note(Note::Created))?;
            Ok(queue)
        })
    }

    /// The members of a group and its rules.
    pub fn group(&mut self, queue: QueueId) -> Result<Group> {
        self.store.transaction(|db| {
            let sql = "SELECT id, name, inviter IS NULL FROM groups WHERE mailbox = ?1";
            let (id, name, joined): (Vec<u8>, String, bool) = db
                .sql
                .query_row(sql, [queue.to_bytes()], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .optional()?
                .ok_or(Error::UnknownConversation)?;
            let id = ConversationId::from_bytes(id);
            let roster = match joined {
                true => Some(Device::open(db)?.roster(&id)?),
                false => None,
            };
            Ok(Group {
                name,
                open: roster.as_ref().is_some_and(|roster| roster.rules.open),
                people: people(db, &id, roster.as_ref())?,
                invited: db
                    .sql
                    .prepare(
                        "SELECT mailbox FROM invited JOIN conversations ON conversation = id
                         WHERE group_id = ?1 ORDER BY conversations.rowid",
                    )?
                    .query_map([id.as_bytes()], |row| row.get(0).map(QueueId::from_bytes))?
                    .collect::<rusqlite::Result<_>>()?,
                changing: exists(db, "changes", &id)?,
            })
        })
    }

    /// Invites the person on the other side of a chat to a group.
    pub fn invite_to_group(&mut self, queue: QueueId, contact: &ConversationId) -> Result<()> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            let group = Membership::load(db, queue)?;
            let roster = group.active_roster(db, &device)?;
            if !roster.may_add(&device.identity()) {
                return Err(Error::NotAllowed);
            }
            let peer = device.peer(contact)?;
            if roster.member(&peer).is_some() {
                return Err(Error::AlreadyMember);
            }
            ensure_same_relay(group.mailbox.address().relay(), &destination(db, contact)?)?;
            if company::is_theirs(db, contact)? {
                return Err(Error::NoCompanies);
            }
            let sql = "INSERT OR IGNORE INTO invited (group_id, conversation) VALUES (?1, ?2)";
            db.sql
                .execute(sql, params![group.id.as_bytes(), contact.as_bytes()])?;
            let sql = "SELECT count(*) FROM invited WHERE group_id = ?1";
            let count = |row: &Row| row.get(0);
            let invited: usize = db.sql.query_row(sql, [group.id.as_bytes()], count)?;
            if roster.members.len() + invited > MAX_MEMBERS {
                return Err(Error::GroupFull);
            }
            let invite = Content::GroupInvite(group.id.clone(), roster.rules.name);
            let id = enqueue(db, contact, &invite)?.id;
            set_id(db, record(db, contact, Author::Me, &invite)?, id)?;
            Ok(())
        })
    }

    /// Takes back an invite. If the person accepts it later, nothing happens.
    pub fn cancel_group_invite(&mut self, queue: QueueId, contact: &ConversationId) -> Result<()> {
        self.store.transaction(|db| {
            let id = Membership::load(db, queue)?.id;
            let sql = "DELETE FROM invited WHERE group_id = ?1 AND conversation = ?2";
            db.sql
                .execute(sql, params![id.as_bytes(), contact.as_bytes()])?;
            Ok(())
        })
    }

    /// Whether [`Client::join_group`] would work.
    pub fn can_join(&mut self, group: &ConversationId) -> Result<bool> {
        self.store
            .transaction(|db| Ok(exists(db, "offers", group)? && !is_group(db, group)?))
    }

    /// Accepts an invite to a group. The other members will see `own_name` and the address
    /// of a new queue. The group works once the member who sent the invite lets this
    /// device in.
    pub fn join_group(&mut self, id: &ConversationId, own_name: &str) -> Result<QueueId> {
        self.store.transaction(|db| {
            if company::is_ours(db)? {
                return Err(Error::NoCompanies);
            }
            if is_group(db, id)? {
                return Err(Error::AlreadyMember);
            }
            let sql = "SELECT conversation, offers.name, relay
                       FROM offers JOIN conversations ON conversation = id
                       JOIN mailboxes ON mailbox = queue WHERE group_id = ?1";
            let (contact, name, relay): (Vec<u8>, String, String) = db
                .sql
                .query_row(sql, [id.as_bytes()], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .optional()?
                .ok_or(Error::UnknownConversation)?;
            let contact = ConversationId::from_bytes(contact);
            let relay = relay.parse().map_err(|_| Error::Damaged)?;

            let device = Device::open(db)?;
            let (mailbox, card) = new_mailbox(db, &relay, own_name)?;
            let key_package = device.group_key_package(&card)?;
            let queue = mailbox.address().queue();
            let sql = "UPDATE mailboxes SET key_package = ?2 WHERE queue = ?1";
            db.sql
                .execute(sql, params![queue.to_bytes(), key_package])?;
            let sql = "INSERT INTO groups (id, mailbox, name, inviter) VALUES (?1, ?2, ?3, ?4)";
            let inviter = device.peer(&contact)?;
            db.sql.execute(
                sql,
                params![id.as_bytes(), queue.to_bytes(), name, inviter.as_bytes()],
            )?;
            enqueue(db, &contact, &Content::GroupJoin(id.clone(), key_package))?;
            forget(db, "offers", id)?;
            Ok(queue)
        })
    }

    /// Changes a group. It takes effect once the relay has accepted it, and may still have
    /// none if the group changes in the meantime.
    pub fn change_group(&mut self, queue: QueueId, change: &GroupChange) -> Result<()> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            let group = Membership::load(db, queue)?;
            let roster = group.active_roster(db, &device)?;
            if !roster.is_admin(&device.identity()) {
                return Err(Error::NotAllowed);
            }
            let change = match change {
                GroupChange::Rename(name) => Change::Rename(clean_name(name)),
                GroupChange::Open(open) => Change::Open(*open),
                GroupChange::Admin(who, false) if roster.rules.admins == [who.clone()] => {
                    return Err(Error::LastAdmin);
                }
                GroupChange::Admin(who, admin) => Change::Admin(who.clone(), *admin),
                // Leaving is something else: see `Client::delete_chat`.
                GroupChange::Remove(who) if *who == device.identity() => {
                    return Err(Error::NotAllowed);
                }
                GroupChange::Remove(who) => Change::Remove(who.clone()),
            };
            group.want(db, &change)?;
            group.settle(db, &device)
        })
    }

    /// What to do with the relay's slots. For each task pass what the slot holds, before
    /// or after, to [`Client::slot_holds`], then ask again.
    pub fn slot_tasks(&mut self) -> Result<Vec<SlotTask>> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            let sql = "SELECT groups.mailbox FROM groups JOIN conversations USING (id)
                       WHERE NOT closed AND (id IN (SELECT group_id FROM claims)
                                             OR id IN (SELECT group_id FROM early))";
            let queues: Vec<[u8; 16]> = db
                .sql
                .prepare(sql)?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let task = |queue| {
                let group = Membership::load(db, QueueId::from_bytes(queue))?;
                Ok(SlotTask {
                    group: group.queue(),
                    slot: group.slot(&device)?.address().clone(),
                    offer: Claim::load(db, &group.id)?.map(|claim| claim.payload),
                })
            };
            queues.into_iter().map(task).collect()
        })
    }

    /// Goes on after a [`SlotTask`]: `held` is what is in the slot now, or `None` if it is
    /// empty.
    pub fn slot_holds(&mut self, task: &SlotTask, held: Option<&[u8]>) -> Result<Option<Event>> {
        self.store.transaction(|db| {
            let device = Device::open(db)?;
            let group = match Membership::load(db, task.group) {
                // Deleted in the meantime.
                Err(Error::UnknownConversation) => return Ok(None),
                group => group?,
            };
            if !device.is_member(&group.id)? || *group.slot(&device)?.address() != task.slot {
                return Ok(None);
            }
            let Some(held) = held else {
                // Whoever starts an epoch fills the slot before writing in it. So those
                // messages are false, or everyone has long moved on.
                forget(db, "early", &group.id)?;
                return Ok(None);
            };
            match Claim::load(db, &group.id)? {
                Some(claim) if claim.payload == held => group.won(db, &device, &claim)?,
                _ => group.follow(db, &device, held)?,
            }
            group.settle(db, &device)?;
            Ok(Some(Event::Group(group.id)))
        })
    }
}

/// What an administrator can change in a group.
#[derive(Clone, PartialEq, Eq)]
pub enum GroupChange {
    Rename(String),
    /// Whether members who are not administrators can add people.
    Open(bool),
    Admin(Identity, bool),
    Remove(Identity),
}

/// A group that this device is in, or has been removed from.
pub(super) struct Membership {
    pub id: ConversationId,
    mailbox: Mailbox,
    attempt: u32,
}

impl Membership {
    fn load(db: &Transaction, queue: QueueId) -> Result<Self> {
        let sql = "SELECT id, attempt FROM groups WHERE mailbox = ?1 AND inviter IS NULL";
        let (id, attempt) = db
            .sql
            .query_row(sql, [queue.to_bytes()], |row| {
                Ok((ConversationId::from_bytes(row.get(0)?), row.get(1)?))
            })
            .optional()?
            .ok_or(Error::UnknownConversation)?;
        Ok(Self {
            id,
            mailbox: Mailbox::load(db, queue)?.ok_or(Error::Damaged)?,
            attempt,
        })
    }

    /// The group with this id, or `None` if it is a chat between two people.
    pub fn find(db: &Transaction, id: &ConversationId) -> Result<Option<Self>> {
        let sql = "SELECT mailbox FROM groups WHERE id = ?1 AND inviter IS NULL";
        let queue = db.sql.query_row(sql, [id.as_bytes()], |row| row.get(0));
        let queue = queue.optional()?.map(QueueId::from_bytes);
        queue.map(|queue| Self::load(db, queue)).transpose()
    }

    /// Saves what the app shows of a group that this device has just entered.
    fn enter(
        db: &Transaction,
        device: &Device,
        id: ConversationId,
        mailbox: Mailbox,
    ) -> Result<Self> {
        let queue = mailbox.address().queue().to_bytes();
        let sql = "INSERT INTO conversations (id, mailbox) VALUES (?1, ?2)";
        db.sql.execute(sql, params![id.as_bytes(), queue])?;
        let sql = "UPDATE groups SET inviter = NULL WHERE id = ?1";
        db.sql.execute(sql, [id.as_bytes()])?;
        let sql = "UPDATE mailboxes SET key_package = NULL WHERE queue = ?1";
        db.sql.execute(sql, [queue])?;
        let group = Self {
            id,
            mailbox,
            attempt: 0,
        };
        group.show(db, &device.roster(&group.id)?)?;
        Ok(group)
    }

    pub fn relay(&self) -> &RelayAddress {
        self.mailbox.address().relay()
    }

    fn queue(&self) -> QueueId {
        self.mailbox.address().queue()
    }

    fn slot(&self, device: &Device) -> Result<Mailbox> {
        device.slot(&self.id, self.mailbox.address().relay(), self.attempt)
    }

    /// Fails if this device has been removed.
    fn active_roster(&self, db: &Transaction, device: &Device) -> Result<Roster> {
        let sql = "SELECT closed FROM conversations WHERE id = ?1";
        let closed = db
            .sql
            .query_row(sql, [self.id.as_bytes()], |row| row.get(0))?;
        if closed {
            return Err(Error::Closed);
        }
        device.roster(&self.id)
    }

    /// Encrypts for all the other members and queues an envelope for each.
    pub fn broadcast(
        &self,
        db: &Transaction,
        device: &Device,
        content: &Content,
    ) -> Result<Queued> {
        let others = others(self.active_roster(db, device)?, &device.identity());
        let message = device.encrypt_to_group(&self.id, &content.encode())?;
        let outbox = Outbox::new(db);
        let envelopes = others.iter().map(|to| outbox.push(to, &message));
        Ok(Queued {
            id: MessageId::of(&message)?,
            envelopes: envelopes.collect::<Result<_>>()?,
        })
    }

    /// Fails if this device can no longer write here.
    pub fn check_active(&self, db: &Transaction, device: &Device) -> Result<()> {
        self.active_roster(db, device).map(drop)
    }

    /// Changes this member's keys if they are old.
    pub fn renew_if_due(&self, db: &Transaction, device: &Device) -> Result<()> {
        let sql = "SELECT renewed FROM groups WHERE id = ?1";
        let renewed: u64 = db
            .sql
            .query_row(sql, [self.id.as_bytes()], |row| row.get(0))?;
        // Another change waiting renews them anyway.
        if now().saturating_sub(renewed) < RENEW_AFTER.as_secs() || exists(db, "changes", &self.id)?
        {
            return Ok(());
        }
        self.want(db, &Change::Renew(None))?;
        self.settle(db, device)
    }

    /// Tells the others what this device's owner is called.
    pub fn introduce(&self, db: &Transaction, device: &Device, name: &str) -> Result<()> {
        self.active_roster(db, device)?;
        self.want(db, &Change::Renew(Some(clean_name(name))))?;
        self.settle(db, device)
    }

    fn want(&self, db: &Transaction, change: &Change) -> Result<()> {
        let sql = "INSERT INTO changes (group_id, change) VALUES (?1, ?2)";
        db.sql
            .execute(sql, params![self.id.as_bytes(), change.encode()])?;
        Ok(())
    }

    /// Does all that can be done now: reads the messages that came early and prepares the
    /// next change.
    fn settle(&self, db: &Transaction, device: &Device) -> Result<()> {
        // Each change that is read may allow others.
        while self.read_early(db, device)? {}
        if !device.is_member(&self.id)? || exists(db, "claims", &self.id)? {
            return Ok(());
        }
        // The group may be in another epoch than when it was loaded.
        let this = Self::load(db, self.queue())?;
        device.withdraw(&this.id)?;
        while let Some((number, change)) = this.next_change(db)? {
            if let Some(commit) = device.propose(&this.id, &change)? {
                let slot = this.slot(device)?.destination()?;
                db.sql.execute(
                    "INSERT INTO claims (group_id, commit_message, welcome, payload)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        this.id.as_bytes(),
                        commit.commit,
                        commit.welcome,
                        slot.seal(&commit.commit)?
                    ],
                )?;
                return Ok(());
            }
            let sql = "DELETE FROM changes WHERE number = ?1";
            db.sql.execute(sql, [number])?;
        }
        Ok(())
    }

    fn next_change(&self, db: &Transaction) -> Result<Option<(i64, Change)>> {
        let sql = "SELECT number, change FROM changes WHERE group_id = ?1 ORDER BY number LIMIT 1";
        let row = |row: &Row| Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?));
        let next = db
            .sql
            .query_row(sql, [self.id.as_bytes()], row)
            .optional()?;
        let decode = |(number, change): (i64, Vec<u8>)| Ok((number, Change::decode(&change)?));
        next.map(decode).transpose()
    }

    /// This device was first: its change is now part of the group's history.
    fn won(&self, db: &Transaction, device: &Device, claim: &Claim) -> Result<()> {
        let before = device.roster(&self.id)?;
        device.apply(&self.id)?;
        if let Some((number, _)) = self.next_change(db)? {
            let sql = "DELETE FROM changes WHERE number = ?1";
            db.sql.execute(sql, [number])?;
        }
        let sql = "UPDATE groups SET renewed = ?2 WHERE id = ?1";
        db.sql.execute(sql, params![self.id.as_bytes(), now()])?;
        self.changed(db, device, &before, &device.identity())?;

        let after = device.roster(&self.id)?;
        let outbox = Outbox::new(db);
        for member in &before.members {
            let address = &member.card.destination;
            if member.identity != device.identity() {
                outbox.push(address, &claim.commit)?;
            }
            if after.member(&member.identity).is_none() {
                // If they left, their queue is gone.
                outbox.orphan(address.address())?;
            }
        }
        for member in &after.members {
            if before.member(&member.identity).is_none() {
                let welcome = claim.welcome.as_ref().ok_or(Error::Damaged)?;
                outbox.push(&member.card.destination, welcome)?;
            }
        }
        Ok(())
    }

    /// Someone else was first, or this device had fallen behind.
    fn follow(&self, db: &Transaction, device: &Device, held: &[u8]) -> Result<()> {
        let before = device.roster(&self.id)?;
        let opened = self.slot(device)?.open(held);
        match opened.and_then(|commit| device.read_from_group(&self.id, &commit)) {
            Ok(Incoming::Changed(by)) => self.changed(db, device, &before, &by),
            Err(error) if !error.blames_the_envelope() => Err(error),
            // All the members find the same thing, and go on to the next one.
            Ok(_) | Err(_) => {
                forget(db, "claims", &self.id)?;
                let sql = "UPDATE groups SET attempt = attempt + 1 WHERE id = ?1";
                db.sql.execute(sql, [self.id.as_bytes()])?;
                Ok(())
            }
        }
    }

    /// Reads what arrived on the group's queue.
    fn read(&self, db: &Transaction, device: &Device, message: &[u8]) -> Result<Option<Event>> {
        if !device.is_member(&self.id)? {
            return Ok(None);
        }
        let before = device.roster(&self.id)?;
        let (author, plaintext) = match device.read_from_group(&self.id, message)? {
            Incoming::Late => return Ok(None),
            Incoming::Early => {
                keep_early(db, &self.id, message)?;
                return Ok(Some(Event::Group(self.id.clone())));
            }
            Incoming::Changed(by) => {
                self.changed(db, device, &before, &by)?;
                return Ok(Some(Event::Group(self.id.clone())));
            }
            Incoming::Message(author, plaintext) => (author, plaintext),
        };
        // From here on the key is used up, so a problem is an event and not an error.
        let content = match Content::decode(&plaintext) {
            Ok(content) => content,
            Err(error) => return Ok(Some(Event::Refused(error))),
        };
        Ok(Some(match content {
            Content::Reply(_, body) if matches!(*body, Content::Spent(_)) => {
                Event::Refused(Error::Rejected)
            }
            Content::Text(_)
            | Content::Media(_)
            | Content::Reply(..)
            | Content::Once(..)
            | Content::Later => {
                let id = MessageId::of(message)?;
                keep(db, &self.id, Author::Member(&author), &content, id)?;
                Event::Message(self.id.clone(), content)
            }
            Content::GroupCall(room) => {
                let call = calls::opened(db, &self.id, Author::Member(&author), room)?;
                Event::GroupCall(self.id.clone(), call)
            }
            Content::Closed => {
                self.leaving(db, device, &before, &author)?;
                Event::Group(self.id.clone())
            }
            Content::ReplyAddress(_)
            | Content::Name(_)
            | Content::GroupInvite(..)
            | Content::GroupJoin(..)
            | Content::Company(..)
            | Content::Call(_)
            | Content::CallRecord(_)
            | Content::GroupCallRecord(_)
            | Content::Arrived(_)
            | Content::Picture(_)
            | Content::Spent(_)
            | Content::Note(_) => Event::Refused(Error::Rejected),
        }))
    }

    /// A member has left. Only another can take them out of the encryption, so every
    /// administrator tries, and the first succeeds.
    fn leaving(
        &self,
        db: &Transaction,
        device: &Device,
        roster: &Roster,
        who: &Identity,
    ) -> Result<()> {
        let sql = "UPDATE people SET leaving = 1
                   WHERE group_id = ?1 AND identity = ?2 AND NOT leaving";
        let new = db
            .sql
            .execute(sql, params![self.id.as_bytes(), who.as_bytes()])?;
        if new == 0 || roster.member(who).is_none() {
            return Ok(());
        }
        record(
            db,
            &self.id,
            Author::Member(who),
            &Content::Note(Note::Left),
        )?;
        if roster.is_admin(&device.identity()) {
            self.want(db, &Change::Remove(who.clone()))?;
        }
        Ok(())
    }

    /// Reads the messages that no longer come early. Returns whether the group changed.
    fn read_early(&self, db: &Transaction, device: &Device) -> Result<bool> {
        let sql = "SELECT message FROM early WHERE group_id = ?1 ORDER BY number";
        let messages: Vec<Vec<u8>> = db
            .sql
            .prepare(sql)?
            .query_map([self.id.as_bytes()], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let before = messages.len();
        forget(db, "early", &self.id)?;
        for message in messages {
            // Those that are still early are put back.
            match self.read(db, device, &message) {
                Err(error) if !error.blames_the_envelope() => return Err(error),
                Ok(_) | Err(_) => {}
            }
        }
        let count = |row: &Row| row.get(0);
        let sql = "SELECT count(*) FROM early WHERE group_id = ?1";
        let left: usize = db.sql.query_row(sql, [self.id.as_bytes()], count)?;
        Ok(0 < left && left < before)
    }

    /// Brings what the app shows up to date with a new epoch, and notes what happened.
    fn changed(
        &self,
        db: &Transaction,
        device: &Device,
        before: &Roster,
        by: &Identity,
    ) -> Result<()> {
        let id = self.id.as_bytes();
        // They were for the slots of the previous epoch.
        forget(db, "claims", &self.id)?;
        let sql = "UPDATE groups SET attempt = 0 WHERE id = ?1";
        db.sql.execute(sql, [id])?;

        let after = device.roster(&self.id)?;
        let me = device.identity();
        let author = if *by == me {
            Author::Me
        } else {
            Author::Member(by)
        };
        let note = |note| record(db, &self.id, author, &Content::Note(note)).map(drop);
        for member in &before.members {
            if after.member(&member.identity).is_some() {
                continue;
            }
            // What had not left yet for them never will.
            let sql = "DELETE FROM outbox WHERE address = ?1";
            let address = member.card.destination.address();
            db.sql.execute(sql, [address.to_string()])?;
            let sql = "SELECT leaving FROM people WHERE group_id = ?1 AND identity = ?2";
            let identity = member.identity.as_bytes();
            let leaving = db
                .sql
                .query_row(sql, params![id, identity], |row| row.get(0))
                .optional()?;
            if leaving != Some(true) {
                note(Note::Removed(member.identity.clone()))?;
            }
        }
        for member in &after.members {
            if before.member(&member.identity).is_none() {
                note(Note::Added(member.identity.clone()))?;
            }
            let was = before.is_admin(&member.identity);
            let is = after.is_admin(&member.identity);
            if was != is {
                note(Note::Admin(member.identity.clone(), is))?;
            }
        }
        if before.rules.name != after.rules.name {
            note(Note::Renamed(after.rules.name.clone()))?;
        }
        if before.rules.open != after.rules.open {
            note(Note::Open(after.rules.open))?;
        }
        self.show(db, &after)?;

        if !device.is_member(&self.id)? {
            let sql = "UPDATE conversations SET closed = 1 WHERE id = ?1";
            db.sql.execute(sql, [id])?;
            for table in ["changes", "early", "invited"] {
                forget(db, table, &self.id)?;
            }
        }
        Ok(())
    }

    /// Saves the names, which are needed even after people have left.
    fn show(&self, db: &Transaction, roster: &Roster) -> Result<()> {
        let sql = "UPDATE groups SET name = ?2 WHERE id = ?1";
        db.sql
            .execute(sql, params![self.id.as_bytes(), roster.rules.name])?;
        let sql = "INSERT INTO people (group_id, identity, name) VALUES (?1, ?2, ?3)
                   ON CONFLICT DO UPDATE SET name = excluded.name, leaving = leaving";
        for member in &roster.members {
            let (identity, name) = (member.identity.as_bytes(), &member.card.name);
            db.sql
                .execute(sql, params![self.id.as_bytes(), identity, name])?;
        }
        Ok(())
    }
}

/// Reads an envelope for a group's queue. `None` if the queue is not a group's.
pub(super) fn receive(
    db: &Transaction,
    device: &Device,
    mailbox: &Mailbox,
    message: &[u8],
) -> Result<Option<Option<Event>>> {
    let queue = mailbox.address().queue();
    let sql = "SELECT id, inviter FROM groups WHERE mailbox = ?1";
    let row: Option<(Vec<u8>, Option<Vec<u8>>)> = db
        .sql
        .query_row(sql, [queue.to_bytes()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    let Some((id, inviter)) = row else {
        return Ok(None);
    };
    let (group, event) = match inviter {
        None => {
            let group = Membership::load(db, queue)?;
            let event = group.read(db, device, message)?;
            (group, event)
        }
        Some(inviter) => {
            let (id, inviter) = (
                ConversationId::from_bytes(id),
                Identity::from_bytes(&inviter),
            );
            match device.join_group(message, &id, &inviter) {
                // Not a welcome: a member that already knows wrote before it arrived.
                Err(Error::Malformed) => {
                    keep_early(db, &id, message)?;
                    return Ok(Some(None));
                }
                result => result?,
            }
            let mailbox = Mailbox::load(db, queue)?.ok_or(Error::Damaged)?;
            let group = Membership::enter(db, device, id, mailbox)?;
            let note = Content::Note(Note::Added(device.identity()));
            record(db, &group.id, Author::Member(&inviter), &note)?;
            let event = Event::Group(group.id.clone());
            (group, Some(event))
        }
    };
    group.settle(db, device)?;
    Ok(Some(event))
}

/// A contact accepts an invite sent from this device.
pub(super) fn accepted(
    db: &Transaction,
    device: &Device,
    contact: &ConversationId,
    id: &ConversationId,
    key_package: Vec<u8>,
) -> Result<Event> {
    let sql = "DELETE FROM invited WHERE group_id = ?1 AND conversation = ?2";
    let expected = db
        .sql
        .execute(sql, params![id.as_bytes(), contact.as_bytes()])?;
    let Some(group) = Membership::find(db, id)?.filter(|_| expected > 0) else {
        return Ok(Event::Refused(Error::Rejected));
    };
    // They can only bring themselves in.
    match device.read_group_key_package(&key_package) {
        Ok(member) if member.identity == device.peer(contact)? => {}
        Ok(_) => return Ok(Event::Refused(Error::WrongIdentity)),
        Err(error) if error.blames_the_envelope() => return Ok(Event::Refused(error)),
        Err(error) => return Err(error),
    }
    group.want(db, &Change::Add(key_package))?;
    group.settle(db, device)?;
    Ok(Event::Group(group.id))
}

/// Remembers an invite from a contact.
pub(super) fn offered(
    db: &Transaction,
    contact: &ConversationId,
    id: &ConversationId,
    name: &str,
) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO offers (group_id, conversation, name) VALUES (?1, ?2, ?3)";
    db.sql.execute(
        sql,
        params![id.as_bytes(), contact.as_bytes(), clean_name(name)],
    )?;
    Ok(())
}

/// Leaves the group that receives on `queue`, if it is one, and deletes all but the
/// conversation and the mailbox. The only administrator must first choose another.
pub(super) fn leave(db: &Transaction, device: &Device, queue: QueueId) -> Result<bool> {
    let sql = "SELECT id FROM groups WHERE mailbox = ?1";
    let id: Option<Vec<u8>> = db
        .sql
        .query_row(sql, [queue.to_bytes()], |row| row.get(0))
        .optional()?;
    let Some(id) = id.map(ConversationId::from_bytes) else {
        return Ok(false);
    };
    if let Some(group) = Membership::find(db, &id)?
        && device.is_member(&id)?
    {
        let me = device.identity();
        let roster = device.roster(&id)?;
        if roster.members.len() > 1 && roster.rules.admins == [me.clone()] {
            return Err(Error::LastAdmin);
        }
        group.broadcast(db, device, &Content::Closed)?;
        for other in others(roster, &me) {
            Outbox::new(db).orphan(other.address())?;
        }
    }
    for table in ["people", "invited", "changes", "claims", "early"] {
        forget(db, table, &id)?;
    }
    let sql = "DELETE FROM groups WHERE id = ?1";
    db.sql.execute(sql, [id.as_bytes()])?;
    Ok(true)
}

/// What else must go when the chat with a contact is deleted.
pub(super) fn forget_contact(db: &Transaction, contact: &ConversationId) -> Result<()> {
    for table in ["offers", "invited"] {
        let sql = format!("DELETE FROM {table} WHERE conversation = ?1");
        db.sql.execute(&sql, [contact.as_bytes()])?;
    }
    Ok(())
}

/// The first change of a group, waiting for a slot.
struct Claim {
    commit: Vec<u8>,
    welcome: Option<Vec<u8>>,
    payload: Vec<u8>,
}

impl Claim {
    fn load(db: &Transaction, id: &ConversationId) -> Result<Option<Self>> {
        let sql = "SELECT commit_message, welcome, payload FROM claims WHERE group_id = ?1";
        let row = |row: &Row| {
            Ok(Self {
                commit: row.get(0)?,
                welcome: row.get(1)?,
                payload: row.get(2)?,
            })
        };
        Ok(db.sql.query_row(sql, [id.as_bytes()], row).optional()?)
    }
}

/// A new queue, and what the other members will know of this device.
fn new_mailbox(db: &Transaction, relay: &RelayAddress, name: &str) -> Result<(Mailbox, Card)> {
    let mailbox = Mailbox::new(relay)?;
    mailbox.save(db)?;
    relays::used(db, relay)?;
    let card = Card {
        name: clean_name(name),
        destination: mailbox.destination()?,
    };
    let sql = "UPDATE mailboxes SET own_name = ?2 WHERE queue = ?1";
    let queue = mailbox.address().queue().to_bytes();
    db.sql.execute(sql, params![queue, card.name])?;
    profile::adopt(db, &card.name)?;
    Ok((mailbox, card))
}

fn others(roster: Roster, me: &Identity) -> Vec<Destination> {
    let members = roster.members.into_iter();
    let others = members.filter(|member| member.identity != *me);
    others.map(|member| member.card.destination).collect()
}

fn people(db: &Transaction, id: &ConversationId, roster: Option<&Roster>) -> Result<Vec<Person>> {
    let sql = "SELECT identity, people.name,
                      (SELECT CASE mailboxes.name WHEN '' THEN peer_name
                              ELSE mailboxes.name END
                       FROM conversations JOIN mailboxes ON mailbox = queue
                       WHERE peer_identity = identity
                       ORDER BY closed, conversations.rowid DESC LIMIT 1),
                      identity IN (SELECT verified.identity FROM verified)
               FROM people WHERE group_id = ?1";
    db.sql
        .prepare(sql)?
        .query_map([id.as_bytes()], |row| {
            Ok((
                row.get::<_, Vec<u8>>(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
            ))
        })?
        .map(|row| {
            let (identity, name, known_as, verified) = row?;
            let identity = Identity::from_bytes(&identity);
            Ok(Person {
                member: roster.is_some_and(|roster| roster.member(&identity).is_some()),
                admin: roster.is_some_and(|roster| roster.is_admin(&identity)),
                identity,
                name,
                known_as,
                verified,
            })
        })
        .collect()
}

fn keep_early(db: &Transaction, id: &ConversationId, message: &[u8]) -> Result<()> {
    let sql = "INSERT INTO early (group_id, message) VALUES (?1, ?2)";
    db.sql.execute(sql, params![id.as_bytes(), message])?;
    // The oldest go first: whoever wrote them has the most chances to be known.
    let sql = "DELETE FROM early WHERE group_id = ?1 AND number NOT IN
               (SELECT number FROM early WHERE group_id = ?1 ORDER BY number DESC LIMIT ?2)";
    db.sql.execute(sql, params![id.as_bytes(), MAX_EARLY])?;
    Ok(())
}

fn is_group(db: &Transaction, id: &ConversationId) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM groups WHERE id = ?1)";
    Ok(db.sql.query_row(sql, [id.as_bytes()], |row| row.get(0))?)
}

/// Whether a table has something about a group. `table` never comes from outside.
fn exists(db: &Transaction, table: &str, id: &ConversationId) -> Result<bool> {
    let sql = format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE group_id = ?1)");
    Ok(db.sql.query_row(&sql, [id.as_bytes()], |row| row.get(0))?)
}

fn forget(db: &Transaction, table: &str, id: &ConversationId) -> Result<()> {
    let sql = format!("DELETE FROM {table} WHERE group_id = ?1");
    db.sql.execute(&sql, [id.as_bytes()])?;
    Ok(())
}
