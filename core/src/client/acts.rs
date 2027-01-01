//! What people do with messages that are already in a chat: deleting them, reacting to them,
//! voting. See ADR 0043.
//!
//! An act travels like a message, and names the one it is about by its [`MessageId`]. It can
//! come before that message, if they are from different devices: then it waits.

use std::time::SystemTime;

use rusqlite::{OptionalExtension as _, params};

use super::groups::Membership;
use super::{
    Author, Client, EDITABLE, Event, at, check_writable, devices, dispatch, files, number_of,
};
use crate::act::{Act, check_reaction};
use crate::content::{Content, MessageId};
use crate::device::{ConversationId, Device, Identity};
use crate::poll::Choices;
use crate::store::Transaction;
use crate::sync::{PastAct, Sync};
use crate::{Error, Result};

/// How many acts of one person in a chat can wait for their message. Of some it will never
/// come, for example because it was deleted here.
const MAX_EARLY: u32 = 200;
/// Past acts travel together up to about this size, in bytes. With one more, of the largest,
/// they still fit in what a relay accepts.
const TOGETHER: usize = 24 * 1024;

/// Stands for the other side of a chat between two people, in the tables.
const PEER: &[u8] = &[0];

/// An emoji that someone has put on a message.
#[derive(Clone, PartialEq, Eq)]
pub struct Reaction {
    /// By this person, with any of their devices.
    pub ours: bool,
    /// In a group, by which other member.
    pub sender: Option<Identity>,
    pub emoji: String,
}

/// What someone has chosen in a poll, which can be nothing any more.
#[derive(Clone, PartialEq, Eq)]
pub struct Vote {
    /// As in [`Reaction`].
    pub ours: bool,
    /// As in [`Reaction`].
    pub sender: Option<Identity>,
    pub choices: Choices,
}

impl<'a> Author<'a> {
    fn code(self) -> &'a [u8] {
        match self {
            Self::Me => &[],
            Self::Peer => PEER,
            Self::Member(identity) => identity.as_bytes(),
        }
    }
}

/// Reads what [`Author::code`] has written.
fn with_author<T>(code: &[u8], work: impl FnOnce(Author) -> T) -> T {
    match code {
        [] => work(Author::Me),
        PEER => work(Author::Peer),
        identity => work(Author::Member(&Identity::from_bytes(identity))),
    }
}

impl Client {
    /// Deletes a message from the devices of this person, and nowhere else.
    pub fn forget_message(&mut self, chat: &ConversationId, number: i64) -> Result<()> {
        self.store.transaction(|db| forget(db, chat, number))
    }

    /// Deletes a message of this person here, and asks everyone else's devices to do the
    /// same. They do, unless someone has modified the app or kept a copy.
    pub fn delete_message(&mut self, chat: &ConversationId, number: i64) -> Result<()> {
        self.store.transaction(|db| {
            if id_of(db, chat, number)?.is_none() {
                // Its file is still leaving, so nobody knows of it.
                let row = Row::load(db, number)?;
                if !row.outgoing || row.delivered {
                    return Err(Error::CannotAnswer);
                }
                return forget(db, chat, number);
            }
            act(db, chat, number, Act::Delete)?;
            // To whoever has not received it yet.
            let sql = "DELETE FROM outbox WHERE message = ?1";
            db.sql.execute(sql, [number])?;
            Ok(())
        })
    }

    /// Puts an emoji on a message, instead of the one before. If it is empty, takes it off.
    pub fn react(&mut self, chat: &ConversationId, number: i64, emoji: &str) -> Result<()> {
        check_reaction(emoji)?;
        self.store
            .transaction(|db| act(db, chat, number, Act::React(emoji.to_owned())))
    }

    /// Changes the text of a message of this person, or what is written with its file, here
    /// and for everyone. All can see that it was changed. Fails with [`Error::TooLate`]
    /// after [`EDITABLE`].
    pub fn edit(&mut self, chat: &ConversationId, number: i64, text: &str) -> Result<()> {
        if text.len() > super::MAX_TEXT {
            return Err(Error::TooLong);
        }
        self.store.transaction(|db| {
            let row = Row::load(db, number)?;
            match row.content.words() {
                Some(_) if !row.outgoing => return Err(Error::CannotAnswer),
                None => return Err(Error::CannotAnswer),
                Some(now) if now == text => return Ok(()),
                Some(_) => {}
            }
            if !in_time(row.time, SystemTime::now()) {
                return Err(Error::TooLate);
            }
            let version = row.edits.checked_add(1).ok_or(Error::CannotAnswer)?;
            act(db, chat, number, Act::Edit(version, text.to_owned()))
        })
    }

    /// Chooses among the answers of a poll, instead of what was chosen before. If there are
    /// none, takes it back.
    pub fn vote(&mut self, chat: &ConversationId, number: i64, choices: Choices) -> Result<()> {
        self.store.transaction(|db| {
            if !matches!(Row::load(db, number)?.content.body(), Content::Poll(_)) {
                return Err(Error::CannotAnswer);
            }
            let (version, now) = vote_of(db, number, Author::Me)?;
            if choices == now {
                return Ok(());
            }
            let version = version.checked_add(1).ok_or(Error::CannotAnswer)?;
            act(db, chat, number, Act::Vote(version, choices))
        })
    }
}

/// Does something with a message here, and tells everyone.
fn act(db: &Transaction, chat: &ConversationId, number: i64, act: Act) -> Result<()> {
    let id = id_of(db, chat, number)?.ok_or(Error::CannotAnswer)?;
    match Membership::find(db, chat)? {
        Some(group) => group.check_active(db, &Device::open(db)?)?,
        None => check_writable(db, chat)?,
    }
    match apply(db, number, Author::Me, &act) {
        Err(Error::Rejected) => Err(Error::CannotAnswer),
        result => result.map(drop),
    }?;
    dispatch(db, chat, &Content::Act(id, act)).map(drop)
}

/// Someone has done something with a message, or this person with another device.
pub(super) fn arrived(
    db: &Transaction,
    chat: &ConversationId,
    author: Author,
    id: MessageId,
    act: &Act,
) -> Result<Option<Event>> {
    let Some((number, changed)) = take(db, chat, author, id, act)? else {
        return Ok(None);
    };
    // This person has read other words. When they write them with another device they know.
    if changed && matches!(act, Act::Edit(..)) && !matches!(author, Author::Me) {
        let sql = "UPDATE messages SET revised = 1 WHERE number = ?1
                   AND number <= (SELECT seen FROM mailboxes JOIN conversations
                                  ON mailbox = queue WHERE id = ?2)";
        db.sql.execute(sql, params![number, chat.as_bytes()])?;
    }
    Ok(Some(Event::Changed(chat.clone())))
}

/// Applies an act, or keeps it until its message comes. Returns the number of the message, if
/// it is here, and whether this has changed it.
fn take(
    db: &Transaction,
    chat: &ConversationId,
    author: Author,
    id: MessageId,
    act: &Act,
) -> Result<Option<(i64, bool)>> {
    match number_of(db, chat, id)? {
        Some(number) => Ok(Some((number, apply(db, number, author, act)?))),
        None => {
            wait(db, chat, author, id, act)?;
            Ok(None)
        }
    }
}

/// Whether what was written then can still be edited. If the clock has gone back it can.
fn in_time(written: SystemTime, now: SystemTime) -> bool {
    now.duration_since(written).unwrap_or_default() < EDITABLE
}

fn wait(
    db: &Transaction,
    chat: &ConversationId,
    author: Author,
    id: MessageId,
    act: &Act,
) -> Result<()> {
    let sql = "INSERT INTO early_acts (conversation, message, author, act) VALUES (?1, ?2, ?3, ?4)";
    let (chat, author) = (chat.as_bytes(), author.code());
    db.sql
        .execute(sql, params![chat, id.to_bytes(), author, act.encode()])?;
    let sql = "DELETE FROM early_acts WHERE conversation = ?1 AND author = ?2 AND number NOT IN
               (SELECT number FROM early_acts WHERE conversation = ?1 AND author = ?2
                ORDER BY number DESC LIMIT ?3)";
    db.sql.execute(sql, params![chat, author, MAX_EARLY])?;
    Ok(())
}

/// A message has arrived: applies what had already been done with it.
pub(super) fn catch_up(db: &Transaction, chat: &ConversationId, id: MessageId) -> Result<()> {
    let sql = "DELETE FROM early_acts WHERE conversation = ?1 AND message = ?2
               RETURNING number, author, act";
    let mut early = db
        .sql
        .prepare(sql)?
        .query_map(params![chat.as_bytes(), id.to_bytes()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<Vec<(i64, Vec<u8>, Vec<u8>)>>>()?;
    early.sort_unstable();
    for (_, author, act) in early {
        let act = Act::decode(&act).map_err(|_| Error::Damaged)?;
        match with_author(&author, |author| arrived(db, chat, author, id, &act)) {
            // It was not theirs to change.
            Ok(_) | Err(Error::Rejected) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// A message in the history, as acts see it.
struct Row {
    outgoing: bool,
    sender: Option<Vec<u8>>,
    delivered: bool,
    edits: u32,
    time: SystemTime,
    content: Content,
}

impl Row {
    fn load(db: &Transaction, number: i64) -> Result<Self> {
        let sql = "SELECT outgoing, sender, delivered, edits, time, content FROM messages
                   WHERE number = ?1";
        let row = db.sql.query_row(sql, [number], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        });
        let (outgoing, sender, delivered, edits, time, content): (_, _, _, _, _, Vec<u8>) =
            row.optional()?.ok_or(Error::CannotAnswer)?;
        Ok(Self {
            outgoing,
            sender,
            delivered,
            edits,
            time: at(time),
            content: Content::decode(&content).map_err(|_| Error::Damaged)?,
        })
    }

    fn is_by(&self, author: Author) -> bool {
        match author {
            Author::Me => self.outgoing,
            Author::Peer => !self.outgoing && self.sender.is_none(),
            Author::Member(identity) => self.sender.as_deref() == Some(identity.as_bytes()),
        }
    }
}

/// Fails with [`Error::Rejected`] if this is not for `author` to do. Changes nothing then.
/// Returns whether it has changed anything: it may have been deleted, or changed again, while
/// this was on its way.
fn apply(db: &Transaction, number: i64, author: Author, act: &Act) -> Result<bool> {
    let row = Row::load(db, number)?;
    match act {
        Act::Delete => {
            if !row.is_by(author) {
                return Err(Error::Rejected);
            }
            if row.content == Content::Deleted {
                return Ok(false);
            }
            if !row.content.is_said() {
                return Err(Error::Rejected);
            }
            files::discard(db, number)?;
            forget_answers(db, number)?;
            let sql = "UPDATE messages SET content = ?2, revised = 0 WHERE number = ?1";
            db.sql
                .execute(sql, params![number, Content::Deleted.encode()])?;
        }
        Act::React(emoji) => {
            if row.content == Content::Deleted {
                return Ok(false);
            }
            if !row.content.is_said() {
                return Err(Error::Rejected);
            }
            let author = author.code();
            if emoji.is_empty() {
                let sql = "DELETE FROM reactions WHERE message = ?1 AND author = ?2";
                db.sql.execute(sql, params![number, author])?;
            } else {
                let sql = "INSERT OR REPLACE INTO reactions (message, author, emoji)
                           VALUES (?1, ?2, ?3)";
                db.sql.execute(sql, params![number, author, emoji])?;
            }
        }
        Act::Edit(version, text) => {
            if !row.is_by(author) {
                return Err(Error::Rejected);
            }
            if row.content == Content::Deleted {
                return Ok(false);
            }
            let now = row.content.words().ok_or(Error::Rejected)?;
            // Two devices of the author may have written the same version. All must agree on
            // one of them.
            if (*version, text.as_str()) <= (row.edits, now) {
                return Ok(false);
            }
            let content = row.content.with_words(text)?;
            let sql = "UPDATE messages SET content = ?2, edits = ?3 WHERE number = ?1";
            db.sql
                .execute(sql, params![number, content.encode(), version])?;
        }
        Act::Vote(version, choices) => {
            let poll = match row.content.body() {
                Content::Poll(poll) => poll,
                Content::Deleted => return Ok(false),
                _ => return Err(Error::Rejected),
            };
            poll.check(*choices)?;
            // As above, for two devices of whoever votes.
            if (*version, *choices) <= vote_of(db, number, author)? {
                return Ok(false);
            }
            let sql = "INSERT OR REPLACE INTO votes (message, author, version, choices)
                       VALUES (?1, ?2, ?3, ?4)";
            db.sql
                .execute(sql, params![number, author.code(), version, choices.bits()])?;
        }
    }
    Ok(true)
}

/// What someone has chosen in a poll, and for the how manieth time: zero if never.
fn vote_of(db: &Transaction, number: i64, author: Author) -> Result<(u32, Choices)> {
    let sql = "SELECT version, choices FROM votes WHERE message = ?1 AND author = ?2";
    let row = |row: &rusqlite::Row| Ok((row.get(0)?, Choices::from_bits(row.get(1)?)));
    let vote = db.sql.query_row(sql, params![number, author.code()], row);
    Ok(vote.optional()?.unwrap_or_default())
}

/// Removes what people have added to a message.
fn forget_answers(db: &Transaction, number: i64) -> Result<()> {
    for sql in [
        "DELETE FROM reactions WHERE message = ?1",
        "DELETE FROM votes WHERE message = ?1",
    ] {
        db.sql.execute(sql, [number])?;
    }
    Ok(())
}

/// The same for all the messages of a chat.
pub(super) fn forget_all_answers(db: &Transaction, chat: &ConversationId) -> Result<()> {
    for sql in [
        "DELETE FROM reactions WHERE message IN
         (SELECT number FROM messages WHERE conversation = ?1)",
        "DELETE FROM votes WHERE message IN
         (SELECT number FROM messages WHERE conversation = ?1)",
    ] {
        db.sql.execute(sql, [chat.as_bytes()])?;
    }
    Ok(())
}

fn id_of(db: &Transaction, chat: &ConversationId, number: i64) -> Result<Option<MessageId>> {
    let sql = "SELECT id FROM messages WHERE number = ?1 AND conversation = ?2";
    let row = |row: &rusqlite::Row| row.get::<_, Option<[u8; 16]>>(0);
    let id = db.sql.query_row(sql, params![number, chat.as_bytes()], row);
    let id = id.optional()?.ok_or(Error::CannotAnswer)?;
    Ok(id.map(MessageId::from_bytes))
}

fn forget(db: &Transaction, chat: &ConversationId, number: i64) -> Result<()> {
    let id = id_of(db, chat, number)?;
    let content = Row::load(db, number)?.content;
    if !content.is_said() && content != Content::Deleted {
        return Err(Error::CannotAnswer);
    }
    remove(db, number)?;
    match id {
        Some(id) => devices::tell(db, &Sync::Removed(chat.clone(), id)),
        None => Ok(()),
    }
}

/// Removes a message from the history, with all that belongs to it. If it was still on its
/// way it leaves all the same.
pub(super) fn remove(db: &Transaction, number: i64) -> Result<()> {
    files::remove(db, number)?;
    // After the other side has closed the chat it would wait forever.
    let sql = "DELETE FROM outbox WHERE message = ?1 AND EXISTS (
                   SELECT 1 FROM messages JOIN conversations ON conversation = conversations.id
                   WHERE messages.number = ?1 AND closed)";
    db.sql.execute(sql, [number])?;
    forget_answers(db, number)?;
    for sql in [
        "UPDATE outbox SET message = NULL WHERE message = ?1",
        "UPDATE conversations SET gone_ours = gone_ours + outgoing,
                                  gone_theirs = gone_theirs + NOT outgoing
         FROM messages WHERE number = ?1 AND conversation = conversations.id",
        "DELETE FROM messages WHERE number = ?1",
    ] {
        db.sql.execute(sql, [number])?;
    }
    Ok(())
}

/// The reactions to the messages of a chat between two numbers, the oldest message first.
pub(super) fn reactions(
    db: &Transaction,
    chat: &ConversationId,
    first: i64,
    last: i64,
) -> Result<Vec<(i64, Reaction)>> {
    let sql = "SELECT message, author, emoji FROM reactions JOIN messages ON number = message
               WHERE conversation = ?1 AND number BETWEEN ?2 AND ?3 ORDER BY message, author";
    let mut statement = db.sql.prepare(sql)?;
    let rows = statement.query_map(params![chat.as_bytes(), first, last], |row| {
        let author: Vec<u8> = row.get(1)?;
        let (ours, sender) = who(&author);
        let emoji = row.get(2)?;
        Ok((
            row.get(0)?,
            Reaction {
                ours,
                sender,
                emoji,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The votes in the polls of a chat between two numbers of messages, the oldest first.
pub(super) fn votes(
    db: &Transaction,
    chat: &ConversationId,
    first: i64,
    last: i64,
) -> Result<Vec<(i64, Vote)>> {
    let sql = "SELECT message, author, choices FROM votes JOIN messages ON number = message
               WHERE conversation = ?1 AND number BETWEEN ?2 AND ?3 ORDER BY message, author";
    let mut statement = db.sql.prepare(sql)?;
    let rows = statement.query_map(params![chat.as_bytes(), first, last], |row| {
        let author: Vec<u8> = row.get(1)?;
        let (ours, sender) = who(&author);
        let choices = Choices::from_bits(row.get(2)?);
        let vote = Vote {
            ours,
            sender,
            choices,
        };
        Ok((row.get(0)?, vote))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether it is this person, or which member of a group.
fn who(author: &[u8]) -> (bool, Option<Identity>) {
    with_author(author, |author| match author {
        Author::Me => (true, None),
        Author::Peer => (false, None),
        Author::Member(identity) => (false, Some(identity.clone())),
    })
}

/// Sends what has been done with the messages of a chat to a device that has just had them.
pub(super) fn send_past(db: &Transaction, chat: &ConversationId, to: &Identity) -> Result<()> {
    let send = |acts| devices::tell(db, &Sync::Acts(to.clone(), chat.clone(), acts));
    let (mut together, mut size) = (Vec::new(), 0);
    each_past(db, chat, true, |act| {
        let more = act.len();
        if size > 0 && size + more > TOGETHER {
            send(std::mem::take(&mut together))?;
            size = 0;
        }
        size += more;
        together.push(act);
        Ok(())
    })?;
    match together.is_empty() {
        true => Ok(()),
        false => send(together),
    }
}

/// What remains of all that has been done with the messages of a chat, also with those that
/// disappear if they are wanted.
pub(super) fn each_past(
    db: &Transaction,
    chat: &ConversationId,
    lasting: bool,
    mut work: impl FnMut(PastAct) -> Result<()>,
) -> Result<()> {
    let sql = "SELECT messages.id, author, emoji FROM reactions JOIN messages ON number = message
               WHERE conversation = ?1 AND messages.id IS NOT NULL
                     AND (?2 OR lasting = 0)
               ORDER BY message DESC, author";
    let mut statement = db.sql.prepare(sql)?;
    let mut rows = statement.query(params![chat.as_bytes(), lasting])?;
    while let Some(row) = rows.next()? {
        work(PastAct {
            message: MessageId::from_bytes(row.get(0)?),
            author: row.get(1)?,
            act: Act::React(row.get(2)?),
        })?;
    }
    let sql = "SELECT messages.id, author, version, choices
               FROM votes JOIN messages ON number = message
               WHERE conversation = ?1 AND messages.id IS NOT NULL
                     AND (?2 OR lasting = 0)
               ORDER BY message DESC, author";
    let mut statement = db.sql.prepare(sql)?;
    let mut rows = statement.query(params![chat.as_bytes(), lasting])?;
    while let Some(row) = rows.next()? {
        work(PastAct {
            message: MessageId::from_bytes(row.get(0)?),
            author: row.get(1)?,
            act: Act::Vote(row.get(2)?, Choices::from_bits(row.get(3)?)),
        })?;
    }
    // The message has its last text already. This tells which one it is.
    let sql = "SELECT id, outgoing, sender, edits, content FROM messages
               WHERE conversation = ?1 AND id IS NOT NULL AND edits > 0
                     AND (?2 OR lasting = 0)
               ORDER BY number DESC";
    let mut statement = db.sql.prepare(sql)?;
    let mut rows = statement.query(params![chat.as_bytes(), lasting])?;
    while let Some(row) = rows.next()? {
        let content = Content::decode(&row.get::<_, Vec<u8>>(4)?).map_err(|_| Error::Damaged)?;
        let Some(text) = content.words() else {
            // It was deleted later.
            continue;
        };
        let author = match (row.get(1)?, row.get::<_, Option<Vec<u8>>>(2)?) {
            (true, _) => Vec::new(),
            (false, Some(sender)) => sender,
            (false, None) => PEER.to_vec(),
        };
        work(PastAct {
            message: MessageId::from_bytes(row.get(0)?),
            author,
            act: Act::Edit(row.get(3)?, text.to_owned()),
        })?;
    }
    Ok(())
}

pub(super) fn adopt_past(db: &Transaction, chat: &ConversationId, acts: &[PastAct]) -> Result<()> {
    for past in acts {
        with_author(&past.author, |author| {
            take(db, chat, author, past.message, &past.act)
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::enqueue;
    use super::*;
    use crate::address::RelayAddress;
    use crate::store::Store;

    fn deliver(from: &mut Client, to: &mut Client) -> Vec<Event> {
        let mut events = Vec::new();
        while let Some(envelope) = from.next_to_send(&[]).unwrap() {
            from.sent(envelope.id).unwrap();
            let queue = envelope.to.queue();
            events.extend(to.receive(queue, envelope.id, &envelope.payload).unwrap());
        }
        events
    }

    #[test]
    fn a_modified_app_cannot_change_what_others_wrote() {
        let client = || Client::open(Store::in_memory().unwrap()).unwrap();
        let (mut alice, mut mallory) = (client(), client());
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let invite = alice.invite(&relay).unwrap();
        let chat = mallory.accept(&invite, &relay).unwrap();
        deliver(&mut mallory, &mut alice);
        alice.send(&chat, "ciao").unwrap();
        deliver(&mut alice, &mut mallory);
        let id = alice.history(&chat, 1).unwrap()[0].id.unwrap();

        let mut say = |act: Act| {
            let send = |db: &Transaction| enqueue(db, &chat, &Content::Act(id, act)).map(drop);
            mallory.store.transaction(send).unwrap();
            let mut events = deliver(&mut mallory, &mut alice);
            events.retain(|event| !matches!(event, Event::Arrived(_)));
            events.pop()
        };
        let refused = say(Act::Delete);
        assert!(matches!(refused, Some(Event::Refused(Error::Rejected))));
        assert!(matches!(
            say(Act::React("👍".into())),
            Some(Event::Changed(_))
        ));
        // Not even before it exists: this is for a message that comes later.
        let send = |db: &Transaction| {
            let id = MessageId::from_bytes([1; 16]);
            arrived(db, &chat, Author::Peer, id, &Act::Delete)?;
            let number = super::super::record(db, &chat, Author::Me, &Content::Text("io".into()))?;
            super::super::set_id(db, number, id)?;
            catch_up(db, &chat, id)
        };
        alice.store.transaction(send).unwrap();
        let said = alice.history(&chat, 10).unwrap();
        let texts = [Content::Text("ciao".into()), Content::Text("io".into())];
        assert!(said.iter().map(|it| &it.content).eq(&texts));
    }

    #[test]
    fn a_message_can_be_edited_for_a_quarter_of_an_hour() {
        let mut alice = Client::open(Store::in_memory().unwrap()).unwrap();
        let mut bob = Client::open(Store::in_memory().unwrap()).unwrap();
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let chat = alice.accept(&bob.invite(&relay).unwrap(), &relay).unwrap();
        deliver(&mut alice, &mut bob);
        alice.send(&chat, "alle 8").unwrap();
        let said = |client: &mut Client| client.history(&chat, 1).unwrap().pop().unwrap();
        let message = said(&mut alice);
        let until = message.editable_until().unwrap();
        assert_eq!(until, message.time + EDITABLE);
        assert!(in_time(message.time, until - Duration::from_secs(1)));
        assert!(!in_time(message.time, until));
        assert!(in_time(message.time, message.time - EDITABLE * 2));

        let age = |client: &mut Client, by: Duration| {
            let sql = "UPDATE messages SET time = time - ?1";
            let work = |db: &Transaction| Ok(db.sql.execute(sql, [by.as_secs()])?);
            client.store.transaction(work).unwrap();
        };
        age(&mut alice, EDITABLE - Duration::from_secs(60));
        alice.edit(&chat, message.number, "alle 9").unwrap();
        deliver(&mut alice, &mut bob);
        age(&mut alice, Duration::from_secs(60));
        let refused = alice.edit(&chat, message.number, "alle 10");
        assert_eq!(refused, Err(Error::TooLate));
        // To say the same again is not an edit.
        alice.edit(&chat, message.number, "alle 9").unwrap();
        // It can still be deleted.
        let theirs = said(&mut bob);
        assert!(theirs.edited && theirs.editable_until().is_none());
        alice.delete_message(&chat, message.number).unwrap();
        assert!(said(&mut alice).editable_until().is_none());
    }

    #[test]
    fn what_waits_for_a_message_has_a_limit() {
        let mut alice = Client::open(Store::in_memory().unwrap()).unwrap();
        let mut bob = Client::open(Store::in_memory().unwrap()).unwrap();
        let relay = RelayAddress::new([1; 32], "relay.example").unwrap();
        let chat = alice.accept(&bob.invite(&relay).unwrap(), &relay).unwrap();
        let work = |db: &Transaction| {
            for number in 0..MAX_EARLY + 20 {
                let mut id = [0; 16];
                id[..4].copy_from_slice(&number.to_be_bytes());
                let id = MessageId::from_bytes(id);
                arrived(db, &chat, Author::Peer, id, &Act::Delete)?;
            }
            arrived(
                db,
                &chat,
                Author::Me,
                MessageId::from_bytes([9; 16]),
                &Act::Delete,
            )?;
            let sql = "SELECT count(*) FROM early_acts";
            Ok(db.sql.query_row(sql, [], |row| row.get::<_, u32>(0))?)
        };
        assert_eq!(alice.store.transaction(work), Ok(MAX_EARLY + 1));
    }
}
