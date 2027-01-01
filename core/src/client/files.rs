//! Files in messages: keeping them, sending them and fetching them. See ADR 0024.
//!
//! A file is sent before the message that tells of it, so that whoever reads the message
//! finds the file. Files are kept in the database, encrypted like everything else, except
//! those that can be opened once: they disappear when that happens, and from the device of
//! whoever sends them as soon as they have left. See ADR 0038.

use rusqlite::{OptionalExtension as _, Row, params};

use super::groups::Membership;
use super::{
    Author, Client, Event, answering, check_writable, circles, company, conversation_on, devices,
    dispatch, drafts, queue_of, record, set_id, timer,
};
use crate::address::{QueueId, RelayAddress};
use crate::content::{Content, MessageId};
use crate::device::{ConversationId, Device};
use crate::mailbox::Mailbox;
use crate::media::{self, About, EraseKey, FileKey, Media, PART, PartId, Viewing};
use crate::store::Transaction;
use crate::sync::Sync;
use crate::{Error, Result};

/// Files up to this size are fetched without asking. In bytes.
const FETCH_ALONE: u64 = 8 * 1024 * 1024;

/// Where the file of a message is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileState {
    /// This device is leaving it on the relay: how many parts, out of how many.
    Sending(u32, u32),
    /// It is large, so it waits for [`Client::fetch_file`].
    Offered,
    /// It is arriving: how many parts, out of how many.
    Fetching(u32, u32),
    Here,
    /// The relay no longer has it, or what it has is not the file.
    Gone,
}

const SENDING: u8 = 0;
const OFFERED: u8 = 1;
const FETCHING: u8 = 2;
const HERE: u8 = 3;
const GONE: u8 = 4;
/// It could be opened once, and was. The row stays only until the relay has erased its parts.
const SPENT: u8 = 5;

impl FileState {
    pub(super) fn read(state: u8, done: u32, size: u64) -> Result<Self> {
        Ok(match state {
            SENDING => Self::Sending(done, media::parts(size)),
            OFFERED => Self::Offered,
            FETCHING => Self::Fetching(done, media::parts(size)),
            HERE => Self::Here,
            GONE => Self::Gone,
            _ => return Err(Error::Damaged),
        })
    }
}

/// Something to do with a part of a file on the relay.
#[derive(Clone, PartialEq, Eq)]
pub struct Transfer {
    /// The number of the message, as in [`Message::number`](super::Message::number).
    pub message: i64,
    pub relay: RelayAddress,
    pub part: PartId,
    pub work: Work,
    number: u32,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Work {
    /// Leave this there, with the key that allows erasing it.
    Send(Vec<u8>, EraseKey),
    Fetch,
    /// It is no longer needed.
    Erase(EraseKey),
}

/// Which files to look at: sending and fetching can go on at the same time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    Up,
    Down,
}

/// How a [`Transfer`] went.
pub enum Outcome {
    /// Sent or erased. What was not there to erase counts too.
    Done,
    Fetched(Vec<u8>),
    /// The relay does not have the part.
    Missing,
}

/// A row of `files`.
struct File {
    message: i64,
    size: u64,
    key: FileKey,
    erase: Option<EraseKey>,
    state: u8,
    done: u32,
}

const COLUMNS: &str = "files.message, size, key, erase, state, done";

impl File {
    fn read(row: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            message: row.get(0)?,
            size: row.get(1)?,
            key: FileKey(row.get(2)?),
            erase: row.get::<_, Option<[u8; 16]>>(3)?.map(EraseKey),
            state: row.get(4)?,
            done: row.get(5)?,
        })
    }

    fn load(db: &Transaction, message: i64) -> Result<Self> {
        let sql = format!("SELECT {COLUMNS} FROM files WHERE message = ?1");
        let file = db.sql.query_row(&sql, [message], Self::read).optional()?;
        file.ok_or(Error::NoFile)
    }

    fn set(&self, db: &Transaction, state: u8, done: u32) -> Result<()> {
        let sql = "UPDATE files SET state = ?2, done = ?3 WHERE message = ?1";
        db.sql.execute(sql, params![self.message, state, done])?;
        Ok(())
    }
}

/// How to send a file, besides what it is.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Manner {
    /// The number of the message that it answers.
    pub answers: Option<i64>,
    /// If set, it can be opened only once. Only a photo, without preview and caption.
    pub once: Option<Viewing>,
    /// It comes from another chat.
    pub forwarded: bool,
}

impl Client {
    /// Saves a file in the history of a chat and starts sending it.
    pub fn send_file(
        &mut self,
        conversation: &ConversationId,
        about: About,
        data: &[u8],
        manner: Manner,
    ) -> Result<()> {
        if manner.once.is_some() {
            about.check_once()?;
        }
        self.store
            .transaction(|db| start(db, conversation, about, data, manner))
    }

    pub fn has_file(&mut self, message: i64) -> Result<bool> {
        self.store
            .transaction(|db| Ok(content_of(db, message)?.media().is_some()))
    }

    /// Sends a message again in other chats, as something that this person has not written.
    /// Its file must be here. In a chat that nobody has joined only a text can go.
    pub fn forward(&mut self, message: i64, to: &[QueueId]) -> Result<()> {
        self.store.transaction(|db| {
            let content = content_of(db, message)?;
            match content.body() {
                Content::Text(text) => {
                    for queue in to {
                        let text = Content::Text(text.clone());
                        let text = text.with_extras(|extras| extras.forwarded = true);
                        drafts::write(db, *queue, text)?;
                    }
                }
                Content::Media(media) => {
                    let file = File::load(db, message)?;
                    if !matches!(file.state, HERE | SENDING) {
                        return Err(Error::NoFile);
                    }
                    let data = read(db, &file)?;
                    let manner = Manner {
                        forwarded: true,
                        ..Manner::default()
                    };
                    for queue in to {
                        let chat = conversation_on(db, *queue)?.ok_or(Error::NotConnected)?;
                        start(db, &chat, media.about.clone(), &data, manner)?;
                    }
                }
                _ => return Err(Error::CannotAnswer),
            }
            Ok(())
        })
    }

    /// The next thing to do with the relay, or `None`. Passes over the messages in `skip`:
    /// a file that has to wait must not hold up the others. Tell how it went with
    /// [`Client::transferred`].
    pub fn next_transfer(
        &mut self,
        direction: Direction,
        skip: &[i64],
    ) -> Result<Option<Transfer>> {
        self.store.transaction(|db| {
            let which = match direction {
                // After the other side has closed the chat it is of no use.
                Direction::Up => "state = 0 AND NOT closed ORDER BY files.message",
                // What someone waits for comes before what only frees the relay.
                Direction::Down => {
                    "state = 2 OR (state IN (3, 5) AND erase IS NOT NULL)
                     ORDER BY state, files.message"
                }
            };
            let sql = format!(
                "SELECT {COLUMNS}, mailbox FROM files JOIN messages ON number = files.message
                 JOIN conversations ON conversation = conversations.id WHERE {which}"
            );
            let mut statement = db.sql.prepare(&sql)?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let file = File::read(row)?;
                if !skip.contains(&file.message) {
                    let queue = QueueId::from_bytes(row.get(6)?);
                    let mailbox = Mailbox::load(db, queue)?.ok_or(Error::Damaged)?;
                    return transfer(db, &file, mailbox.address().relay()).map(Some);
                }
            }
            Ok(None)
        })
    }

    /// Notes how a transfer went. Returns an event if something on the screen changed.
    ///
    /// Does nothing if the message has been deleted in the meantime.
    pub fn transferred(&mut self, transfer: &Transfer, outcome: Outcome) -> Result<Option<Event>> {
        self.store.transaction(|db| {
            let file = match File::load(db, transfer.message) {
                Err(Error::NoFile) => return Ok(None),
                file => file?,
            };
            let conversation = conversation_of(db, file.message)?;
            let expected = match transfer.work {
                Work::Send(..) => file.state == SENDING,
                Work::Fetch => file.state == FETCHING,
                // It may have been opened while a part was being erased.
                Work::Erase(_) => matches!(file.state, HERE | SPENT),
            };
            if !expected || file.done != transfer.number {
                return Ok(None);
            }
            let done = file.done + 1;
            let last = done == media::parts(file.size);
            match (file.state, outcome) {
                (SENDING, Outcome::Done) if last => {
                    // The parts on the relay are now for the others to erase.
                    let sql = "UPDATE files SET erase = NULL WHERE message = ?1";
                    db.sql.execute(sql, [file.message])?;
                    file.set(db, HERE, done)?;
                    announce(db, &conversation, file.message)?;
                    if let Content::Once(..) = content_of(db, file.message)?.body() {
                        spend(db, file.message)?;
                    }
                }
                (FETCHING, Outcome::Fetched(sealed)) => {
                    let len = media::part_len(file.size, file.done);
                    match file.key.open(file.done, len, &sealed) {
                        Ok(part) => {
                            add_part(db, file.message, file.done, &part)?;
                            // From here on `done` counts the parts erased.
                            let (state, done) = if last { (HERE, 0) } else { (FETCHING, done) };
                            file.set(db, state, done)?;
                        }
                        Err(Error::Rejected) => give_up(db, &file)?,
                        Err(error) => return Err(error),
                    }
                }
                (FETCHING, Outcome::Missing) => give_up(db, &file)?,
                (SPENT, _) if last => {
                    let sql = "DELETE FROM files WHERE message = ?1";
                    db.sql.execute(sql, [file.message])?;
                    return Ok(None);
                }
                (HERE | SPENT, _) => {
                    file.set(db, file.state, done)?;
                    if last {
                        let sql = "UPDATE files SET erase = NULL WHERE message = ?1";
                        db.sql.execute(sql, [file.message])?;
                    }
                    return Ok(None);
                }
                (SENDING, _) => file.set(db, SENDING, done)?,
                _ => return Err(Error::Damaged),
            }
            Ok(Some(Event::File(conversation)))
        })
    }

    /// Asks for a file that was not fetched alone, or tries again one that was not there.
    pub fn fetch_file(&mut self, message: i64) -> Result<()> {
        self.store.transaction(|db| {
            let file = File::load(db, message)?;
            // That relay may be one that this device has never used.
            let sql = "SELECT restored IS NOT NULL FROM mailboxes WHERE queue = ?1";
            let queue = queue_of(db, &conversation_of(db, message)?)?;
            if db
                .sql
                .query_row(sql, [queue.to_bytes()], |row| row.get(0))?
            {
                return Err(Error::NoFile);
            }
            match file.state {
                OFFERED | GONE => file.set(db, FETCHING, 0),
                _ => Ok(()),
            }
        })
    }

    /// The file of a message. Fails with [`Error::NoFile`] if it is not here, or if it can
    /// be opened only once: see [`Client::open_once`].
    pub fn file(&mut self, message: i64) -> Result<Vec<u8>> {
        self.store.transaction(|db| {
            let file = File::load(db, message)?;
            let here = matches!(file.state, HERE | SENDING);
            if !here || !matches!(content_of(db, message)?.body(), Content::Media(_)) {
                return Err(Error::NoFile);
            }
            read(db, &file)
        })
    }

    /// Opens a file that can be opened once: from here on it exists only in what this
    /// returns, whatever happens to the app.
    pub fn open_once(&mut self, message: i64) -> Result<Vec<u8>> {
        self.store.transaction(|db| {
            let file = File::load(db, message)?;
            let once = matches!(content_of(db, message)?.body(), Content::Once(..));
            // Whoever sends it has no reason to look at it again.
            if file.state != HERE || !once {
                return Err(Error::NoFile);
            }
            let data = read(db, &file)?;
            spend(db, message)?;
            let sql = "SELECT id FROM messages WHERE number = ?1";
            let id: Option<[u8; 16]> = db.sql.query_row(sql, [message], |row| row.get(0))?;
            if let Some(id) = id.map(MessageId::from_bytes) {
                let chat = conversation_of(db, message)?;
                devices::tell(db, &Sync::Opened(chat, id))?;
            }
            Ok(data)
        })
    }
}

/// Saves a file in the history of a chat, ready to leave.
fn start(
    db: &Transaction,
    conversation: &ConversationId,
    about: About,
    data: &[u8],
    manner: Manner,
) -> Result<()> {
    let group = Membership::find(db, conversation)?;
    // Now, and not when the file is already on the relay.
    match &group {
        Some(group) => group.check_active(db, &Device::open(db)?)?,
        None => {
            check_writable(db, conversation)?;
            if company::left_to_us(db, conversation)? == Some(0) {
                return Err(Error::MustWait);
            }
        }
    }
    // If it is for more than one device, none of them can erase it.
    let shared = group.is_some()
        || circles::ready(db, conversation)?.is_some()
        || devices::has_others(db, &Device::open(db)?)?;
    let (media, erase) = Media::new(about, data.len() as u64, shared)?;
    let (size, key) = (media.size(), media.key);
    let mut content = match manner.once {
        Some(viewing) => Content::Once(media, viewing),
        None => Content::Media(media),
    };
    if let Some(number) = manner.answers {
        content = answering(db, conversation, number, content)?;
    }
    if manner.forwarded {
        content = content.with_extras(|extras| extras.forwarded = true);
    }
    let content = timer::dressed(db, conversation, content)?;
    let message = record(db, conversation, Author::Me, &content)?;
    let sql = "INSERT INTO files (message, size, key, erase, state)
                       VALUES (?1, ?2, ?3, ?4, ?5)";
    db.sql
        .execute(sql, params![message, size, key.0, erase.0, SENDING])?;
    for (number, part) in (0..).zip(data.chunks(PART)) {
        add_part(db, message, number, part)?;
    }
    Ok(())
}

fn read(db: &Transaction, file: &File) -> Result<Vec<u8>> {
    let size = usize::try_from(file.size).map_err(|_| Error::Damaged)?;
    let mut data = Vec::with_capacity(size);
    let mut statement = db
        .sql
        .prepare("SELECT data FROM parts WHERE message = ?1 ORDER BY number")?;
    let mut rows = statement.query([file.message])?;
    while let Some(row) = rows.next()? {
        data.extend_from_slice(row.get_ref(0)?.as_blob().map_err(|_| Error::Damaged)?);
    }
    if data.len() != size {
        return Err(Error::Damaged);
    }
    Ok(data)
}

/// Forgets a file for good, with its key, its parts and its size.
fn spend(db: &Transaction, message: i64) -> Result<()> {
    let content = content_of(db, message)?;
    let kind = content.media().ok_or(Error::Damaged)?.about.kind;
    let content = content.with_body(Content::Spent(kind));
    let sql = "UPDATE messages SET content = ?2 WHERE number = ?1";
    db.sql.execute(sql, params![message, content.encode()])?;
    db.sql
        .execute("DELETE FROM parts WHERE message = ?1", [message])?;
    // What is still on the relay must first be erased there.
    let sql = "DELETE FROM files WHERE message = ?1 AND erase IS NULL";
    db.sql.execute(sql, [message])?;
    let sql = "UPDATE files SET state = ?2 WHERE message = ?1";
    db.sql.execute(sql, params![message, SPENT])?;
    Ok(())
}

fn transfer(db: &Transaction, file: &File, relay: &RelayAddress) -> Result<Transfer> {
    let number = file.done;
    let (part, work) = match (file.state, file.erase) {
        (SENDING, Some(erase)) => {
            let sql = "SELECT data FROM parts WHERE message = ?1 AND number = ?2";
            let params = params![file.message, number];
            let data: Vec<u8> = db.sql.query_row(sql, params, |row| row.get(0))?;
            let (part, sealed) = file.key.seal(number, &data)?;
            (part, Work::Send(sealed, erase))
        }
        (HERE | SPENT, Some(erase)) => (file.key.part_id(number)?, Work::Erase(erase)),
        (FETCHING, _) => (file.key.part_id(number)?, Work::Fetch),
        _ => return Err(Error::Damaged),
    };
    Ok(Transfer {
        message: file.message,
        relay: relay.clone(),
        part,
        work,
        number,
    })
}

/// The file is on the relay: queues the message that tells of it.
fn announce(db: &Transaction, conversation: &ConversationId, message: i64) -> Result<()> {
    let sent = send(db, conversation, message, &content_of(db, message)?);
    match sent {
        // It happened while the file was leaving. The message stays as not sent.
        Err(Error::Closed) => Ok(()),
        result => result,
    }
}

/// Encrypts a message of the history and queues it.
pub(super) fn send(
    db: &Transaction,
    conversation: &ConversationId,
    message: i64,
    content: &Content,
) -> Result<()> {
    let queued = dispatch(db, conversation, content)?;
    set_id(db, message, queued.id)?;
    let sql = "UPDATE outbox SET message = ?2 WHERE id = ?1";
    for envelope in queued.envelopes {
        db.sql.execute(sql, params![envelope.to_bytes(), message])?;
    }
    Ok(())
}

/// A message with a file has arrived.
pub(super) fn arrived(db: &Transaction, message: i64, media: &Media) -> Result<()> {
    // The other devices of this person may not have fetched it yet.
    let erase = match devices::has_others(db, &Device::open(db)?)? {
        true => None,
        false => media.erase.map(|key| key.0),
    };
    let state = match media.size() {
        ..=FETCH_ALONE => FETCHING,
        _ => OFFERED,
    };
    let sql = "INSERT INTO files (message, size, key, erase, state) VALUES (?1, ?2, ?3, ?4, ?5)";
    let params = params![message, media.size(), media.key.0, erase, state];
    db.sql.execute(sql, params)?;
    Ok(())
}

/// The same for one from before this device was in the chat: nobody knows whether the relay
/// still has it, so it waits for someone to want it.
pub(super) fn past(db: &Transaction, message: i64, media: &Media) -> Result<()> {
    arrived(db, message, media)?;
    let sql = "UPDATE files SET state = ?2 WHERE message = ?1";
    db.sql.execute(sql, params![message, OFFERED])?;
    Ok(())
}

/// Gives `work` the parts of the file of a message, if it has one and it is here.
pub(super) fn each_part(
    db: &Transaction,
    message: i64,
    mut work: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let sql = "SELECT data FROM parts JOIN files USING (message)
               WHERE message = ?1 AND state = ?2 ORDER BY number";
    let mut statement = db.sql.prepare(sql)?;
    let mut rows = statement.query([message, HERE.into()])?;
    while let Some(row) = rows.next()? {
        work(row.get_ref(0)?.as_blob().map_err(|_| Error::Damaged)?)?;
    }
    Ok(())
}

/// The file of a message that comes from a copy, while its parts are read.
pub(super) struct Restoring {
    message: i64,
    size: u64,
    /// How much there is, and in how many parts.
    here: u64,
    parts: u32,
}

impl Restoring {
    /// Until all of it is there, there is none: the relay deleted it long ago, and must not
    /// know that someone still has its name.
    pub fn new(db: &Transaction, message: i64, media: &Media) -> Result<Self> {
        let sql = "UPDATE files SET state = ?2 WHERE message = ?1";
        db.sql.execute(sql, params![message, GONE])?;
        Ok(Self {
            message,
            size: media.size(),
            here: 0,
            parts: 0,
        })
    }

    pub fn add(&mut self, db: &Transaction, data: &[u8]) -> Result<()> {
        self.here += data.len() as u64;
        if self.here > self.size {
            return Err(Error::DamagedBackup);
        }
        add_part(db, self.message, self.parts, data)?;
        self.parts += 1;
        if self.here == self.size {
            let sql = "UPDATE files SET state = ?2 WHERE message = ?1";
            db.sql.execute(sql, params![self.message, HERE])?;
        }
        Ok(())
    }
}

/// This person has opened on another device a photo that can be opened once.
pub(super) fn opened_elsewhere(db: &Transaction, message: i64) -> Result<()> {
    match content_of(db, message)?.body() {
        Content::Once(..) => spend(db, message),
        _ => Ok(()),
    }
}

/// The author of a message has deleted it, so its file goes too. What the relay still has of
/// it is erased, if this device can.
pub(super) fn discard(db: &Transaction, message: i64) -> Result<()> {
    let file = match File::load(db, message) {
        Err(Error::NoFile) => return Ok(()),
        file => file?,
    };
    if file.erase.is_none() {
        return remove(db, message);
    }
    db.sql
        .execute("DELETE FROM parts WHERE message = ?1", [message])?;
    let erased = match file.state {
        HERE | SPENT => file.done,
        _ => 0,
    };
    file.set(db, SPENT, erased)
}

/// Deletes the file of a message, if it has one. Parts still on the relay expire by
/// themselves.
pub(super) fn remove(db: &Transaction, message: i64) -> Result<()> {
    for table in ["parts", "files"] {
        let sql = format!("DELETE FROM {table} WHERE message = ?1");
        db.sql.execute(&sql, [message])?;
    }
    Ok(())
}

/// Deletes the files of a conversation. Parts still on the relay expire by themselves.
pub(super) fn forget(db: &Transaction, conversation: &ConversationId) -> Result<()> {
    for table in ["parts", "files"] {
        let sql = format!(
            "DELETE FROM {table} WHERE message IN
             (SELECT number FROM messages WHERE conversation = ?1)"
        );
        db.sql.execute(&sql, [conversation.as_bytes()])?;
    }
    Ok(())
}

fn give_up(db: &Transaction, file: &File) -> Result<()> {
    let sql = "DELETE FROM parts WHERE message = ?1";
    db.sql.execute(sql, [file.message])?;
    file.set(db, GONE, 0)
}

fn add_part(db: &Transaction, message: i64, number: u32, data: &[u8]) -> Result<()> {
    let sql = "INSERT INTO parts (message, number, data) VALUES (?1, ?2, ?3)";
    db.sql.execute(sql, params![message, number, data])?;
    Ok(())
}

fn content_of(db: &Transaction, message: i64) -> Result<Content> {
    let sql = "SELECT content FROM messages WHERE number = ?1";
    let content: Vec<u8> = db.sql.query_row(sql, [message], |row| row.get(0))?;
    Content::decode(&content).map_err(|_| Error::Damaged)
}

fn conversation_of(db: &Transaction, message: i64) -> Result<ConversationId> {
    let sql = "SELECT conversation FROM messages WHERE number = ?1";
    let id = db.sql.query_row(sql, [message], |row| row.get(0))?;
    Ok(ConversationId::from_bytes(id))
}
