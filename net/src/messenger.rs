//! Keeps the device's chats in step with the relay, in the background.
//!
//! One thread sends messages, two move files, and one per chat receives. They share the
//! [`Client`], which saves every step, so stopping at any moment loses nothing. A call has
//! threads of its own while it lasts: see [`crate::call`].

mod calls;
mod group_calls;
mod nicknames;
mod recovery;

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use tacita_core::address::{QueueId, RelayAddress};
use tacita_core::call::{CallSecret, RoomId, Side};
use tacita_core::client::calls::IncomingCall;
use tacita_core::client::files::{Direction, Manner, Outcome, Work};
use tacita_core::client::groups::GroupChange;
use tacita_core::client::{Client, Event};
use tacita_core::content::CallOutcome;
use tacita_core::device::{ConversationId, Identity};
use tacita_core::domain::Domain;
use tacita_core::invite::{Invite, LinkCode, PublicId};
use tacita_core::mailbox::Mailbox;
use tacita_core::media::About;
use tacita_core::poll::Poll;

use crate::call::{self, Call, Ending, Phase, State};
use crate::dns;
use crate::group_call::{Attendee, NoCamera};
use crate::link::lock;
use crate::relay::{self, Connection};
use crate::video::Picture;
pub use calls::AnyCall;
pub use nicknames::Answer;

/// How long a request for new envelopes stays open. Short enough to soon notice a
/// connection that died in silence.
const LONG_POLL: Duration = Duration::from_secs(20);
/// The same in the background, where every request wakes the phone.
const IDLE_POLL: Duration = Duration::from_secs(4 * 60);
/// Waits between attempts double from the first to the second.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(60);
/// How often a company's device looks whether to prove its domain again.
const PROVE_POLL: Duration = Duration::from_secs(60 * 60);

/// The longest wait for messages to disappear, and the shortest: times are in seconds.
const TIME_POLL: Duration = Duration::from_secs(60);
const SHORTEST: Duration = Duration::from_millis(100);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Core(#[from] tacita_core::Error),
    #[error(transparent)]
    Relay(#[from] relay::Error),
    #[error(transparent)]
    Dns(#[from] dns::Error),
    /// One at a time.
    #[error("there is already a call")]
    InCall,
    #[error("already closed")]
    Closed,
}

type Result<T> = std::result::Result<T, Error>;

/// Something the interface may want to show.
pub enum Update {
    /// An incoming envelope was processed and saved.
    Received(Event),
    /// At least one envelope reached the relay.
    Sent,
    /// The relay cannot be used. Attempts go on; [`Update::Online`] follows.
    Offline(relay::Error),
    Online,
    /// This device could not save something, for example because its disk is full.
    /// The message stays on the relay and is tried again.
    NotSaved(tacita_core::Error),
    /// A call has started, changed or ended.
    Call(CallStatus),
    /// Someone has called while this device's owner did not or could not answer.
    MissedCall(ConversationId),
    /// Sound of the call: who it is from, a number that grows, and the sound. Some may be
    /// missing. It comes many times a second, so do not take long. In a call between two it
    /// is always from zero, and in a group see [`Tag::to_number`].
    ///
    /// [`Tag::to_number`]: tacita_core::group_call::Tag::to_number
    Voice(u64, u64, Vec<u8>),
    /// What the camera of someone sees. The same, and who it is from.
    Picture(u64, Picture),
}

/// The call of this moment, or the one that has just ended.
#[derive(Debug)]
pub struct CallStatus {
    pub conversation: ConversationId,
    /// Started by this device.
    pub outgoing: bool,
    pub state: State,
    /// Who else is in the call, if it is of a group.
    pub people: Option<Vec<Attendee>>,
    /// Why this device cannot show anything in the call of a group.
    pub no_camera: Option<NoCamera>,
    /// Why the relay cannot be used, with [`Ending::Failed`].
    pub problem: Option<relay::Error>,
}

/// Closes the database when dropped. Threads that are still waiting for the relay
/// then end by themselves.
pub struct Messenger(Arc<Shared>);

struct Shared {
    /// Empty once closed.
    client: Mutex<Option<Client>>,
    on_update: Box<dyn Fn(Update) + Send + Sync>,
    online: Mutex<bool>,
    alarm: Alarm,
    receivers: Mutex<Receivers>,
    resolvers: Vec<SocketAddr>,
    /// The relays known to take files.
    take_files: Mutex<HashSet<RelayAddress>>,
    call: Mutex<calls::Calls>,
}

/// The threads that receive, one per queue.
#[derive(Default)]
struct Receivers {
    idle: bool,
    /// Grows when they are all replaced. The old ones end after their last request.
    generation: u64,
    queues: HashSet<QueueId>,
}

impl Messenger {
    /// Starts sending and receiving. `on_update` is called from other threads and
    /// may call the messenger.
    pub fn start(
        client: Client,
        on_update: impl Fn(Update) + Send + Sync + 'static,
    ) -> Result<Self> {
        Self::start_asking(client, dns::RESOLVERS.to_vec(), on_update)
    }

    /// Like [`Messenger::start`], but asks other DNS servers. For tests.
    pub fn start_asking(
        client: Client,
        resolvers: Vec<SocketAddr>,
        on_update: impl Fn(Update) + Send + Sync + 'static,
    ) -> Result<Self> {
        let messenger = Self(Arc::new(Shared {
            client: Mutex::new(Some(client)),
            on_update: Box::new(on_update),
            online: Mutex::new(true),
            alarm: Alarm::default(),
            receivers: Mutex::default(),
            resolvers,
            take_files: Mutex::default(),
            call: Mutex::default(),
        }));
        let shared = messenger.0.clone();
        thread::spawn(move || shared.keep_sending());
        let shared = messenger.0.clone();
        thread::spawn(move || shared.keep_proving());
        let shared = messenger.0.clone();
        thread::spawn(move || shared.keep_nickname());
        let shared = messenger.0.clone();
        thread::spawn(move || shared.keep_time());
        for direction in [Direction::Up, Direction::Down] {
            let shared = messenger.0.clone();
            thread::spawn(move || shared.keep_moving(direction));
        }
        messenger.0.receive_on_new()?;
        Ok(messenger)
    }

    /// Reads or changes saved data. For what involves the network use the other
    /// methods, which also wake the threads.
    pub fn with_client<T>(
        &self,
        work: impl FnOnce(&mut Client) -> tacita_core::Result<T>,
    ) -> Result<T> {
        self.0.with_client(work)
    }

    /// The same, for changes that the other devices of this person, or the other sides of
    /// the chats, should know.
    pub fn change<T>(&self, work: impl FnOnce(&mut Client) -> tacita_core::Result<T>) -> Result<T> {
        let result = self.with_client(work)?;
        self.0.alarm.ring();
        Ok(result)
    }

    /// Creates an invite for one person. Saves nothing if the relay does not answer.
    pub fn invite(&self, relay: &RelayAddress) -> Result<Invite> {
        Connection::new(relay).check()?;
        let invite = self.with_client(|client| client.invite(relay))?;
        self.0.receive_on_new()?;
        Ok(invite)
    }

    /// Starts the chat that an invite offers, receiving on `relay`. Saves nothing if
    /// the relay does not answer. Returns the queue that identifies the chat.
    pub fn accept(&self, invite: &Invite, relay: &RelayAddress) -> Result<QueueId> {
        Connection::new(relay).check()?;
        let queue = self.with_client(|client| {
            let conversation = client.accept(invite, relay)?;
            let mut chats = client.chats()?.into_iter();
            chats
                .find(|chat| chat.conversation.as_ref() == Some(&conversation))
                .map(|chat| chat.queue)
                .ok_or(tacita_core::Error::UnknownConversation)
        })?;
        self.0.receive_on_new()?;
        self.0.alarm.ring();
        Ok(queue)
    }

    /// Creates a public id, or replaces it. Saves nothing if the relay does not answer. See
    /// [`Client::publish`].
    pub fn publish(&self, relay: &RelayAddress) -> Result<PublicId> {
        Connection::new(relay).check()?;
        let id = self.with_client(|client| client.publish(relay))?;
        self.0.receive_on_new()?;
        // The old one, if any, must be deleted.
        self.0.alarm.ring();
        Ok(id)
    }

    /// See [`Client::unpublish`].
    pub fn unpublish(&self) -> Result<()> {
        self.with_client(Client::unpublish)?;
        self.0.alarm.ring();
        Ok(())
    }

    /// Writes to someone by their public id, receiving on `relay`. Saves nothing if the
    /// relay does not answer. See [`Client::request`].
    pub fn request(
        &self,
        id: &PublicId,
        relay: &RelayAddress,
        own_name: &str,
        text: &str,
    ) -> Result<QueueId> {
        Connection::new(relay).check()?;
        let queue = self.with_client(|client| client.request(id, relay, own_name, text))?;
        self.0.receive_on_new()?;
        self.0.alarm.ring();
        Ok(queue)
    }

    /// See [`Client::accept_stranger`].
    pub fn accept_stranger(&self, number: i64) -> Result<QueueId> {
        let queue = self.with_client(|client| client.accept_stranger(number))?;
        self.0.receive_on_new()?;
        self.0.alarm.ring();
        Ok(queue)
    }

    /// Chooses how the other side sees this device's owner. See [`Client::introduce`].
    pub fn introduce(&self, queue: QueueId, name: &str) -> Result<()> {
        self.with_client(|client| client.introduce(queue, name))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// See [`Client::set_profile_name`].
    pub fn set_profile_name(&self, name: &str) -> Result<()> {
        self.with_client(|client| client.set_profile_name(name))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// See [`Client::set_profile_picture`].
    pub fn set_profile_picture(&self, picture: &[u8]) -> Result<()> {
        self.with_client(|client| client.set_profile_picture(picture))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// Adds a relay to those to propose. Saves nothing if it does not answer, so that nobody
    /// finds out only when they need it. See [`Client::add_relay`].
    pub fn add_relay(&self, relay: &RelayAddress) -> Result<()> {
        Connection::new(relay).check()?;
        self.with_client(|client| client.add_relay(relay))
    }

    /// Chooses the global relay, or none. Changes nothing if it does not answer, or if it
    /// cannot keep nicknames. See [`Client::set_global`].
    pub fn set_global(&self, relay: Option<&RelayAddress>) -> Result<()> {
        if let Some(relay) = relay {
            Connection::new(relay).check_names()?;
        }
        self.change(|client| client.set_global(relay))
    }

    /// Creates a group with only this device in it. Saves nothing if the relay does not
    /// answer. Returns the queue that identifies it.
    pub fn create_group(
        &self,
        relay: &RelayAddress,
        name: &str,
        own_name: &str,
    ) -> Result<QueueId> {
        Connection::new(relay).check_slots()?;
        let queue = self.with_client(|client| client.create_group(relay, name, own_name))?;
        self.0.receive_on_new()?;
        Ok(queue)
    }

    /// See [`Client::invite_to_group`].
    pub fn invite_to_group(&self, group: QueueId, contact: &ConversationId) -> Result<()> {
        self.with_client(|client| client.invite_to_group(group, contact))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// See [`Client::join_group`].
    pub fn join_group(&self, group: &ConversationId, own_name: &str) -> Result<QueueId> {
        let queue = self.with_client(|client| client.join_group(group, own_name))?;
        self.0.receive_on_new()?;
        self.0.alarm.ring();
        Ok(queue)
    }

    /// See [`Client::change_group`].
    pub fn change_group(&self, group: QueueId, change: &GroupChange) -> Result<()> {
        self.with_client(|client| client.change_group(group, change))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// Lets another device ask to be of this person. Saves nothing if the relay does not
    /// answer. See [`Client::start_linking`].
    pub fn start_linking(&self, relay: &RelayAddress) -> Result<LinkCode> {
        Connection::new(relay).check()?;
        let code = self.with_client(|client| client.start_linking(relay))?;
        self.0.receive_on_new()?;
        Ok(code)
    }

    /// See [`Client::stop_linking`].
    pub fn stop_linking(&self) -> Result<()> {
        self.change(Client::stop_linking)
    }

    /// See [`Client::approve`].
    pub fn approve(&self, candidate: i64, own_name: &str) -> Result<()> {
        self.change(|client| client.approve(candidate, own_name))?;
        self.0.receive_on_new()
    }

    /// Asks to be a device of someone. Saves nothing if the relay does not answer. See
    /// [`Client::link_to`].
    pub fn link_to(&self, code: &LinkCode, name: &str) -> Result<String> {
        Connection::new(code.destination.address().relay()).check()?;
        let digits = self.change(|client| client.link_to(code, name))?;
        self.0.receive_on_new()?;
        Ok(digits)
    }

    /// See [`Client::cancel_link`].
    pub fn cancel_link(&self) -> Result<()> {
        self.change(Client::cancel_link)
    }

    /// See [`Client::unlink`].
    pub fn unlink(&self, device: &Identity) -> Result<()> {
        self.change(|client| client.unlink(device))
    }

    /// Asks the DNS for the proof that the domain names this device, and makes this the
    /// device of a company. See [`Client::become_company`].
    pub fn become_company(&self, domain: &Domain) -> Result<()> {
        let proof = dns::prove(domain, &self.0.resolvers)?;
        self.with_client(|client| client.become_company(domain, &proof))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// See [`Client::block`]. The relay and the other side learn it as soon as the relay can
    /// be reached.
    pub fn block(&self, queue: QueueId) -> Result<()> {
        self.with_client(|client| client.block(queue))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// Saves a text, which leaves as soon as the relay can be reached.
    pub fn send(&self, conversation: &ConversationId, text: &str) -> Result<()> {
        self.with_client(|client| client.send(conversation, text))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// The same for a chat that perhaps nobody has joined yet. See [`Client::write`].
    pub fn write(&self, queue: QueueId, text: &str) -> Result<()> {
        self.with_client(|client| client.write(queue, text))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// Writes with an answer or mentions. See [`Client::say`].
    pub fn say(
        &self,
        conversation: &ConversationId,
        text: &str,
        answers: Option<i64>,
        mentions: &[Identity],
    ) -> Result<()> {
        self.change(|client| client.say(conversation, text, answers, mentions))
    }

    /// Asks a question to a chat. See [`Client::ask`].
    pub fn ask(
        &self,
        conversation: &ConversationId,
        poll: Poll,
        answers: Option<i64>,
    ) -> Result<()> {
        self.change(|client| client.ask(conversation, poll, answers))
    }

    /// Sends a message again in other chats. See [`Client::forward`].
    pub fn forward(&self, message: i64, to: &[QueueId]) -> Result<()> {
        if self.with_client(|client| client.has_file(message))? {
            let chats = self.with_client(Client::chats)?;
            let chosen = chats.iter().filter(|chat| to.contains(&chat.queue));
            for conversation in chosen.filter_map(|chat| chat.conversation.as_ref()) {
                self.0.check_files(conversation)?;
            }
        }
        self.change(|client| client.forward(message, to))
    }

    /// Answers a message. See [`Client::reply`].
    pub fn reply(&self, conversation: &ConversationId, to: i64, text: &str) -> Result<()> {
        self.with_client(|client| client.reply(conversation, to, text))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// Saves a file, which leaves as soon as the relay can be reached, followed by the
    /// message that tells of it. See [`Client::send_file`].
    pub fn send_file(
        &self,
        conversation: &ConversationId,
        about: About,
        data: &[u8],
        manner: Manner,
    ) -> Result<()> {
        self.0.check_files(conversation)?;
        self.with_client(|client| client.send_file(conversation, about, data, manner))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// See [`Client::open_once`].
    pub fn open_once(&self, message: i64) -> Result<Vec<u8>> {
        let data = self.with_client(|client| client.open_once(message))?;
        // Perhaps the relay still has it.
        self.0.alarm.ring();
        Ok(data)
    }

    /// See [`Client::fetch_file`].
    pub fn fetch_file(&self, message: i64) -> Result<()> {
        self.with_client(|client| client.fetch_file(message))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// Calls the other person of a chat. What follows arrives as [`Update::Call`]. With
    /// `films` it is a video call: the camera of this device is on.
    pub fn call(&self, conversation: &ConversationId, films: bool) -> Result<()> {
        self.0.call(conversation, films)
    }

    /// Enters the call of a group, or starts one if there is none. The rest is as with
    /// [`Messenger::call`], but it goes on also if this device leaves.
    pub fn call_group(&self, group: &ConversationId) -> Result<()> {
        self.0.call_group(group)
    }

    /// Finds out, in the background, whether the calls of a group that seem to be going on
    /// are over. Call it when they are on the screen.
    pub fn check_group_calls(&self, group: &ConversationId) {
        let (shared, group) = (self.0.clone(), group.clone());
        thread::spawn(move || shared.check_group_calls(&group));
    }

    /// Tells the others in a call of a group that this device is silent on purpose.
    pub fn mute(&self, muted: bool) {
        if let Some(active) = &mut lock(&self.0.call).active {
            active.muted = muted;
            if let AnyCall::Group(call) = &active.call {
                call.mute(muted);
            }
        }
    }

    /// Says whether this device's camera is on.
    pub fn film(&self, on: bool) {
        if let Some(active) = &mut lock(&self.0.call).active {
            active.films = on;
            active.call.film(on);
        }
    }

    /// Answers whoever is calling.
    pub fn answer(&self) {
        if let Some(call) = self.active_call() {
            call.answer();
        }
    }

    /// The call of this moment. While someone is calling it has not been answered yet.
    pub fn active_call(&self) -> Option<AnyCall> {
        let calls = lock(&self.0.call);
        calls.active.as_ref().map(|active| active.call.clone())
    }

    /// Ends the call, or declines it.
    pub fn hang_up(&self) {
        if let Some(call) = self.active_call() {
            call.hang_up();
        }
    }

    /// Deletes a chat, or an invite, from this device at once. The relay and the other
    /// side learn it as soon as the relay can be reached.
    pub fn delete_chat(&self, queue: QueueId) -> Result<()> {
        let chats = self.with_client(Client::chats)?;
        let chat = chats.into_iter().find(|chat| chat.queue == queue);
        let calls = lock(&self.0.call);
        if let (Some(chat), Some(call)) = (chat, &calls.active)
            && chat.conversation.as_ref() == Some(&call.conversation)
        {
            call.call.hang_up();
        }
        drop(calls);
        self.with_client(|client| client.delete_chat(queue))?;
        self.0.alarm.ring();
        Ok(())
    }

    /// Looks for messages right now. Call it when the app returns to the screen:
    /// the system may have cut its connections without telling.
    pub fn refresh(&self) -> Result<()> {
        self.0.alarm.ring();
        for mailbox in self.with_client(Client::mailboxes)? {
            let shared = self.0.clone();
            thread::spawn(move || {
                let connection = Connection::new(mailbox.address().relay());
                while let Ok(true) = shared.receive_one(&connection, &mailbox, Duration::ZERO) {}
            });
        }
        Ok(())
    }

    /// Tell when the app leaves the screen (`true`) and when it returns (`false`).
    /// Messages still arrive at once, but a lost connection takes longer to notice:
    /// call [`Messenger::refresh`] every now and then.
    pub fn set_idle(&self, idle: bool) -> Result<()> {
        {
            let mut receivers = lock(&self.0.receivers);
            if std::mem::replace(&mut receivers.idle, idle) == idle || idle {
                return Ok(());
            }
            // Their requests may last for minutes on connections that are long dead.
            receivers.generation += 1;
            receivers.queues.clear();
        }
        self.0.receive_on_new()
    }
}

impl Drop for Messenger {
    fn drop(&mut self) {
        self.hang_up();
        lock(&self.0.client).take();
        self.0.alarm.ring();
    }
}

impl Shared {
    fn with_client<T>(
        &self,
        work: impl FnOnce(&mut Client) -> tacita_core::Result<T>,
    ) -> Result<T> {
        let mut client = lock(&self.client);
        Ok(work(client.as_mut().ok_or(Error::Closed)?)?)
    }

    fn keep_sending(&self) {
        let mut retry = Retry::default();
        // Kept open between messages, one per recipient.
        let mut connections = HashMap::new();
        loop {
            let rings = self.alarm.rings();
            // Groups first: once a change is made there are envelopes to send.
            let changed = self.change_groups();
            let (sent, deleted) = (self.flush(&mut connections), self.delete_queues());
            match changed.and(sent).and(deleted) {
                Ok(()) => {
                    retry = Retry::default();
                    self.alarm.wait(rings, None);
                }
                Err(Error::Closed) => return,
                Err(error) => {
                    self.report(error);
                    connections.clear();
                    retry.wait(&self.alarm, rings);
                }
            }
        }
    }

    /// Moves files one part at a time.
    fn keep_moving(&self, direction: Direction) {
        let mut retry = Retry::default();
        loop {
            let rings = self.alarm.rings();
            match self.move_files(direction) {
                Ok(()) => {
                    retry = Retry::default();
                    self.alarm.wait(rings, None);
                }
                Err(Error::Closed) => return,
                Err(error) => {
                    self.report(error);
                    retry.wait(&self.alarm, rings);
                }
            }
        }
    }

    fn move_files(&self, direction: Direction) -> Result<()> {
        let mut refused = Vec::new();
        let mut problem = None;
        // One for each file, so that the relay does not learn that two are related.
        let mut connection: Option<(i64, Connection)> = None;
        while let Some(transfer) =
            self.with_client(|client| client.next_transfer(direction, &refused))?
        {
            let (_, relay) = match connection.take() {
                Some(open) if open.0 == transfer.message => connection.insert(open),
                _ => connection.insert((transfer.message, Connection::new(&transfer.relay))),
            };
            let result = match &transfer.work {
                Work::Send(payload, key) => {
                    let sent = relay.send_part(transfer.part, *key, payload);
                    sent.map(|()| Outcome::Done)
                }
                Work::Fetch => relay.fetch_part(transfer.part).map(|part| match part {
                    Some(part) => Outcome::Fetched(part),
                    None => Outcome::Missing,
                }),
                Work::Erase(key) => {
                    let erased = relay.erase_part(transfer.part, *key);
                    erased.map(|()| Outcome::Done)
                }
            };
            match result {
                Ok(outcome) => {
                    let event =
                        self.with_client(|client| client.transferred(&transfer, outcome))?;
                    self.now_online();
                    if let Some(event) = event {
                        if direction == Direction::Up {
                            // Perhaps the message can leave now.
                            self.alarm.ring();
                        }
                        (self.on_update)(Update::Received(event));
                    }
                }
                Err(error) if error.is_refusal() => {
                    refused.push(transfer.message);
                    problem = Some(error);
                }
                Err(error) => return Err(error.into()),
            }
        }
        problem.map_or(Ok(()), |error| Err(error.into()))
    }

    /// Fails if the relay of a chat is too old for files. If it cannot be reached there is
    /// no way to know, and the file waits like any message.
    fn check_files(&self, conversation: &ConversationId) -> Result<()> {
        let mailbox = self.with_client(|client| {
            let mut chats = client.chats()?.into_iter();
            let chat = chats.find(|chat| chat.conversation.as_ref() == Some(conversation));
            let queue = chat.ok_or(tacita_core::Error::UnknownConversation)?.queue;
            let mut mailboxes = client.mailboxes()?.into_iter();
            // Missing if the chat is blocked: the core then refuses the file.
            Ok(mailboxes.find(|mailbox| mailbox.address().queue() == queue))
        })?;
        let Some(mailbox) = mailbox else {
            return Ok(());
        };
        let relay = mailbox.address().relay();
        if lock(&self.take_files).contains(relay) || !*lock(&self.online) {
            return Ok(());
        }
        match Connection::new(relay).check_files() {
            Ok(()) => {
                lock(&self.take_files).insert(relay.clone());
                Ok(())
            }
            Err(relay::Error::TooOld) => Err(relay::Error::TooOld.into()),
            Err(_) => Ok(()),
        }
    }

    /// Removes the messages whose time is over.
    fn keep_time(&self) {
        loop {
            let rings = self.alarm.rings();
            let limit = match self.with_client(Client::expire) {
                Err(Error::Closed) => return,
                // Perhaps the disk is full.
                Err(_) => Some(TIME_POLL),
                Ok(expired) => {
                    for chat in expired.chats {
                        (self.on_update)(Update::Received(Event::Changed(chat)));
                    }
                    let left = expired
                        .next
                        .map(|next| next.duration_since(SystemTime::now()));
                    // Not for long: while the device sleeps this time does not pass.
                    left.map(|left| left.unwrap_or_default().clamp(SHORTEST, TIME_POLL))
                }
            };
            self.alarm.wait(rings, limit);
        }
    }

    /// If this is a company's device, proves its domain again when it is time.
    fn keep_proving(&self) {
        let mut failed: Option<Instant> = None;
        loop {
            let rings = self.alarm.rings();
            let resting = failed.is_some_and(|when| when.elapsed() < PROVE_POLL);
            let due = match self.with_client(Client::company_to_prove) {
                Err(Error::Closed) => return,
                due => due.unwrap_or_default().filter(|_| !resting),
            };
            if let Some(domain) = due {
                failed = self.prove_again(&domain).is_err().then(Instant::now);
            }
            // For anyone else there is nothing to do until something changes.
            let company = self.with_client(Client::company);
            let limit = (!matches!(company, Ok(None))).then_some(PROVE_POLL);
            self.alarm.wait(rings, limit);
        }
    }

    fn prove_again(&self, domain: &Domain) -> Result<()> {
        let proof = dns::prove(domain, &self.resolvers)?;
        self.with_client(|client| match client.company()? {
            Some(current) if current == *domain => client.become_company(domain, &proof),
            // Changed while asking.
            _ => Ok(()),
        })
    }

    /// Sends what is waiting, in order for each recipient.
    fn flush(&self, connections: &mut HashMap<QueueId, Connection>) -> Result<()> {
        let mut refused = Vec::new();
        let mut problem = None;
        while let Some(envelope) = self.with_client(|client| client.next_to_send(&refused))? {
            let connection = connections
                .entry(envelope.to.queue())
                .or_insert_with(|| Connection::new(envelope.to.relay()));
            match connection.deliver(&envelope) {
                Ok(()) => {
                    self.with_client(|client| client.sent(envelope.id))?;
                    self.now_online();
                    (self.on_update)(Update::Sent);
                }
                Err(relay::Error::NoQueue)
                    if self.with_client(|client| client.undeliverable(envelope.id))? => {}
                // The relay is there, but not for this envelope: a missing or full
                // queue says nothing about the others.
                Err(error) if error.is_refusal() => {
                    refused.push(envelope.to);
                    problem = Some(error);
                }
                Err(error) => return Err(error.into()),
            }
        }
        problem.map_or(Ok(()), |error| Err(error.into()))
    }

    /// Makes the changes to groups that are waiting, and finds out those that this device
    /// has missed.
    fn change_groups(&self) -> Result<()> {
        loop {
            let tasks = self.with_client(Client::slot_tasks)?;
            if tasks.is_empty() {
                return Ok(());
            }
            for task in tasks {
                // A new connection for each: slots must not look related.
                let connection = Connection::new(task.slot.relay());
                let slot = task.slot.queue();
                let held = match &task.offer {
                    Some(offer) => Some(connection.claim_slot(slot, offer)?),
                    None => connection.read_slot(slot)?,
                };
                let event = self.with_client(|client| client.slot_holds(&task, held.as_deref()))?;
                self.now_online();
                if let Some(event) = event {
                    self.received(event);
                }
            }
            // The nickname may have come here from a device that has just been removed.
            self.alarm.ring();
        }
    }

    fn received(&self, event: Event) {
        if let Event::Group(group) = &event {
            self.follow_group(group);
        }
        (self.on_update)(Update::Received(event));
    }

    /// Deletes from the relay the queues of deleted chats.
    fn delete_queues(&self) -> Result<()> {
        let mut problem = None;
        for queue in self.with_client(Client::queues_to_delete)? {
            let id = queue.address.queue();
            let connection = Connection::new(queue.address.relay());
            match connection.delete_queue(id, queue.read_key) {
                Ok(()) => self.with_client(|client| client.queue_deleted(id))?,
                // The others may be on a relay that does answer.
                Err(error) => problem = Some(error),
            }
        }
        problem.map_or(Ok(()), |error| Err(error.into()))
    }

    /// Starts receiving on the mailboxes that nobody is looking at.
    fn receive_on_new(self: &Arc<Self>) -> Result<()> {
        let mailboxes = self.with_client(Client::mailboxes)?;
        let mut receivers = lock(&self.receivers);
        let generation = receivers.generation;
        for mailbox in mailboxes {
            if receivers.queues.insert(mailbox.address().queue()) {
                let shared = self.clone();
                thread::spawn(move || shared.keep_receiving(&mailbox, generation));
            }
        }
        Ok(())
    }

    fn keep_receiving(self: &Arc<Self>, mailbox: &Mailbox, generation: u64) {
        let connection = Connection::new(mailbox.address().relay());
        let (queue, key) = (mailbox.address().queue(), mailbox.read_key());
        let mut retry = Retry::default();
        let mut created = false;
        while let Some(wait) = self.next_wait(queue, generation) {
            let rings = self.alarm.rings();
            let result = if created {
                self.receive_one(&connection, mailbox, wait).map(drop)
            } else {
                connection.create_queue(queue, key).map_err(Error::from)
            };
            match result {
                Ok(()) => {
                    created = true;
                    retry = Retry::default();
                    self.now_online();
                }
                Err(Error::Closed) => return,
                Err(error) => {
                    // The relay may have forgotten the queue: after a long absence
                    // it does so on purpose (ADR 0012).
                    created = false;
                    self.report(error);
                    retry.wait(&self.alarm, rings);
                }
            }
        }
    }

    /// How long the next request may last, or `None` if this thread must end.
    fn next_wait(&self, queue: QueueId, generation: u64) -> Option<Duration> {
        match self.with_client(|client| client.receives_on(queue)) {
            // Without this check it would create the queue of a deleted chat again.
            Ok(false) | Err(Error::Closed) => return None,
            // A problem of the disk may pass.
            Ok(true) | Err(_) => {}
        }
        let receivers = lock(&self.receivers);
        if receivers.generation != generation {
            return None;
        }
        Some(if receivers.idle { IDLE_POLL } else { LONG_POLL })
    }

    /// Fetches, saves and only then confirms one envelope. `false` if there is none.
    fn receive_one(
        self: &Arc<Self>,
        connection: &Connection,
        mailbox: &Mailbox,
        wait: Duration,
    ) -> Result<bool> {
        let (queue, key) = (mailbox.address().queue(), mailbox.read_key());
        let Some((id, payload)) = connection.fetch(queue, key, wait)? else {
            return Ok(false);
        };
        let event = self.with_client(|client| client.receive(queue, id, &payload))?;
        // If this fails the envelope comes back and is recognised.
        let _ = connection.confirm(queue, key, id);
        // Perhaps there is something to answer, a change to make or a file to fetch, or a
        // chat that has begun on another device of this person.
        self.alarm.ring();
        self.receive_on_new()?;
        if let Some(Event::Call(conversation, incoming)) = event {
            self.clone().receive_call(conversation, incoming)?;
        } else if let Some(Event::CallElsewhere(conversation, record)) = event {
            self.call_taken(conversation, record);
        } else if let Some(Event::GroupCall(group, call)) = event {
            // It may ask the relay, and the queue of the group must not wait.
            let shared = self.clone();
            thread::spawn(move || {
                let received = shared.receive_group_call(&group, call);
                shared.report_if_failed(received);
            });
        } else if let Some(event) = event {
            self.received(event);
        }
        Ok(true)
    }

    fn now_online(&self) {
        if !std::mem::replace(&mut *lock(&self.online), true) {
            (self.on_update)(Update::Online);
        }
    }

    fn report(&self, error: Error) {
        match error {
            Error::Closed | Error::Dns(_) | Error::InCall => {}
            Error::Core(error) => (self.on_update)(Update::NotSaved(error)),
            // The relay is there; it just has no such queue, or no room.
            Error::Relay(error) if error.is_refusal() => self.now_online(),
            Error::Relay(error) => {
                if std::mem::replace(&mut *lock(&self.online), false) {
                    (self.on_update)(Update::Offline(error));
                }
            }
        }
    }
}

/// Lets sleeping threads be woken, all together.
#[derive(Default)]
struct Alarm {
    rings: Mutex<u64>,
    rang: Condvar,
}

impl Alarm {
    /// Read this before looking for work, then pass it to [`Alarm::wait`].
    fn rings(&self) -> u64 {
        *lock(&self.rings)
    }

    fn ring(&self) {
        *lock(&self.rings) += 1;
        self.rang.notify_all();
    }

    /// Returns whether it rang. At once if it did after `seen` was read, so no ring is
    /// missed.
    fn wait(&self, seen: u64, limit: Option<Duration>) -> bool {
        let deadline = limit.map(|limit| Instant::now() + limit);
        let mut rings = lock(&self.rings);
        while *rings == seen {
            let Some(deadline) = deadline else {
                rings = self
                    .rang
                    .wait(rings)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let result = self.rang.wait_timeout(rings, left);
            rings = result.unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

struct Retry(Duration);

impl Default for Retry {
    fn default() -> Self {
        Self(FIRST_RETRY)
    }
}

impl Retry {
    /// Waits longer after each failure. When it rings somebody wants something now, so
    /// it starts again from the shortest wait: writing many messages without a network
    /// must not delay them.
    fn wait(&mut self, alarm: &Alarm, seen: u64) {
        let limit = self.next();
        if alarm.wait(seen, Some(limit)) {
            *self = Self::default();
        }
    }

    fn next(&mut self) -> Duration {
        let now = self.0;
        self.0 = (now * 2).min(LAST_RETRY);
        now
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_dns;

    #[test]
    fn proving_again_does_not_bring_a_company_back() {
        use dnssec_prover::rr::{RR, Txt};
        use tacita_core::domain::{Answer, record_value};

        let store = tacita_core::store::Store::in_memory().unwrap();
        let answer = |proof: &[u8], _: &str| {
            // The text is the last record, after its length in one byte.
            let text = proof[proof.len() - 71..].to_vec();
            Ok(Answer {
                texts: vec![String::from_utf8(text).unwrap()],
                signed: 0..=u64::MAX,
            })
        };
        let mut client = Client::trusting(store, answer).unwrap();
        let text = record_value(&client.identity().unwrap());
        assert_eq!(text.len(), 71);
        let records = vec![RR::Txt(Txt {
            name: "_tacita.shop.example.".try_into().unwrap(),
            data: text.as_str().try_into().unwrap(),
        })];
        let dns = fake_dns::serve(records);
        let messenger = Messenger::start_asking(client, vec![dns.address], |_| {}).unwrap();
        let domain: Domain = "shop.example".parse().unwrap();
        let company = || messenger.with_client(Client::company).unwrap();

        messenger.become_company(&domain).unwrap();
        messenger.0.prove_again(&domain).unwrap();
        assert_eq!(company(), Some(domain.clone()));
        messenger.with_client(Client::leave_company).unwrap();
        messenger.0.prove_again(&domain).unwrap();
        assert_eq!(company(), None);
    }

    #[test]
    fn receivers_from_before_an_absence_end() {
        let store = tacita_core::store::Store::in_memory().unwrap();
        let mut client = Client::open(store).unwrap();
        // Nobody answers there.
        let relay = RelayAddress::new([1; 32], "127.0.0.1:1").unwrap();
        let invite = client.invite(&relay).unwrap();
        let queue = invite.destination.address().queue();
        let messenger = Messenger::start(client, |_| {}).unwrap();
        assert_eq!(messenger.0.next_wait(queue, 0), Some(LONG_POLL));
        messenger.set_idle(true).unwrap();
        assert_eq!(messenger.0.next_wait(queue, 0), Some(IDLE_POLL));
        messenger.set_idle(false).unwrap();
        assert_eq!(messenger.0.next_wait(queue, 0), None);
        assert_eq!(messenger.0.next_wait(queue, 1), Some(LONG_POLL));
        // Already on the screen: nothing to replace.
        messenger.set_idle(false).unwrap();
        assert_eq!(messenger.0.next_wait(queue, 1), Some(LONG_POLL));

        messenger.delete_chat(queue).unwrap();
        assert_eq!(messenger.0.next_wait(queue, 1), None);
    }

    #[test]
    fn a_ring_before_waiting_is_not_missed() {
        let alarm = Alarm::default();
        let seen = alarm.rings();
        alarm.ring();
        assert!(alarm.wait(seen, None)); // Would hang.
        let start = Instant::now();
        let rang = alarm.wait(alarm.rings(), Some(Duration::from_millis(50)));
        assert!(!rang);
        assert!(start.elapsed() >= Duration::from_millis(50));
    }

    #[test]
    fn retries_slow_down_up_to_a_limit() {
        let mut retry = Retry::default();
        let waits: Vec<_> = (0..8).map(|_| retry.next().as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);

        // Someone writes: try soon again.
        let alarm = Alarm::default();
        let seen = alarm.rings();
        alarm.ring();
        retry.wait(&alarm, seen);
        assert_eq!(retry.next(), FIRST_RETRY);
        retry.0 = Duration::from_millis(1);
        let seen = alarm.rings();
        retry.wait(&alarm, seen); // Nobody does.
        assert_eq!(retry.next(), Duration::from_millis(2));
    }
}
