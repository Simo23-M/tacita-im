//! Keeps the device's chats in step with the relay, in the background.
//!
//! One thread sends and one per chat receives. They share the [`Client`], which
//! saves every step, so stopping at any moment loses nothing.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tacita_core::address::{QueueId, RelayAddress};
use tacita_core::client::{Client, Event};
use tacita_core::device::ConversationId;
use tacita_core::invite::Invite;
use tacita_core::mailbox::Mailbox;

use crate::relay::{self, Connection};

/// How long a request for new envelopes stays open.
const LONG_POLL: u8 = 20;
/// Waits between attempts double from the first to the second.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Core(#[from] tacita_core::Error),
    #[error(transparent)]
    Relay(#[from] relay::Error),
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
}

impl Messenger {
    /// Starts sending and receiving. `on_update` is called from other threads and
    /// may call the messenger.
    pub fn start(
        mut client: Client,
        on_update: impl Fn(Update) + Send + Sync + 'static,
    ) -> Result<Self> {
        let mailboxes = client.mailboxes()?;
        let messenger = Self(Arc::new(Shared {
            client: Mutex::new(Some(client)),
            on_update: Box::new(on_update),
            online: Mutex::new(true),
            alarm: Alarm::default(),
        }));
        let shared = messenger.0.clone();
        thread::spawn(move || shared.keep_sending());
        for mailbox in mailboxes {
            messenger.receive_on(mailbox);
        }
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

    /// Creates an invite for one person. Saves nothing if the relay does not answer.
    pub fn invite(&self, relay: &RelayAddress) -> Result<Invite> {
        Connection::new(relay).check()?;
        let invite = self.with_client(|client| client.invite(relay))?;
        self.receive_on_new(invite.destination.address().queue())?;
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
        self.receive_on_new(queue)?;
        self.0.alarm.ring();
        Ok(queue)
    }

    /// Saves a text, which leaves as soon as the relay can be reached.
    pub fn send(&self, conversation: &ConversationId, text: &str) -> Result<()> {
        self.with_client(|client| client.send(conversation, text))?;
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
                while let Ok(true) = shared.receive_one(&connection, &mailbox, 0) {}
            });
        }
        Ok(())
    }

    fn receive_on_new(&self, queue: QueueId) -> Result<()> {
        let mailboxes = self.with_client(Client::mailboxes)?;
        let mut new = mailboxes.into_iter();
        if let Some(mailbox) = new.find(|mailbox| mailbox.address().queue() == queue) {
            self.receive_on(mailbox);
        }
        Ok(())
    }

    fn receive_on(&self, mailbox: Mailbox) {
        let shared = self.0.clone();
        thread::spawn(move || shared.keep_receiving(&mailbox));
    }
}

impl Drop for Messenger {
    fn drop(&mut self) {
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
            match self.flush(&mut connections) {
                Ok(()) => {
                    retry = Retry::default();
                    self.alarm.wait(rings, None);
                }
                Err(Error::Closed) => return,
                Err(error) => {
                    self.report(error);
                    connections.clear();
                    self.alarm.wait(rings, Some(retry.next()));
                }
            }
        }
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
                // Only this queue is missing or full: go on with the others.
                Err(error @ relay::Error::Refused(_)) => {
                    refused.push(envelope.to);
                    problem = Some(error);
                }
                Err(error) => return Err(error.into()),
            }
        }
        problem.map_or(Ok(()), |error| Err(error.into()))
    }

    fn keep_receiving(&self, mailbox: &Mailbox) {
        let connection = Connection::new(mailbox.address().relay());
        let (queue, key) = (mailbox.address().queue(), mailbox.read_key());
        let mut retry = Retry::default();
        let mut created = false;
        loop {
            let rings = self.alarm.rings();
            let result = if created {
                self.receive_one(&connection, mailbox, LONG_POLL).map(drop)
            } else {
                connection.create_queue(queue, key).map_err(Error::from)
            };
            match result {
                Ok(()) => {
                    created = true;
                    retry = Retry::default();
                    self.now_online();
                    if lock(&self.client).is_none() {
                        return;
                    }
                }
                Err(Error::Closed) => return,
                Err(error) => {
                    // The relay may have forgotten the queue: after a long absence
                    // it does so on purpose (ADR 0012).
                    created = false;
                    self.report(error);
                    self.alarm.wait(rings, Some(retry.next()));
                    if lock(&self.client).is_none() {
                        return;
                    }
                }
            }
        }
    }

    /// Fetches, saves and only then confirms one envelope. `false` if there is none.
    fn receive_one(&self, connection: &Connection, mailbox: &Mailbox, wait: u8) -> Result<bool> {
        let (queue, key) = (mailbox.address().queue(), mailbox.read_key());
        let Some((id, payload)) = connection.fetch(queue, key, wait)? else {
            return Ok(false);
        };
        let event = self.with_client(|client| client.receive(queue, id, &payload))?;
        // If this fails the envelope comes back and is recognised.
        let _ = connection.confirm(queue, key, id);
        if let Some(event) = event {
            (self.on_update)(Update::Received(event));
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
            Error::Closed => {}
            Error::Core(error) => (self.on_update)(Update::NotSaved(error)),
            // The relay is there; it just has no such queue, or no room.
            Error::Relay(relay::Error::Refused(_)) => self.now_online(),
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

    /// Returns at once if it rang after `seen` was read, so no ring is missed.
    fn wait(&self, seen: u64, limit: Option<Duration>) {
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
                return;
            }
            let result = self.rang.wait_timeout(rings, left);
            rings = result.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

struct Retry(Duration);

impl Default for Retry {
    fn default() -> Self {
        Self(FIRST_RETRY)
    }
}

impl Retry {
    fn next(&mut self) -> Duration {
        let now = self.0;
        self.0 = (now * 2).min(LAST_RETRY);
        now
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_before_waiting_is_not_missed() {
        let alarm = Alarm::default();
        let seen = alarm.rings();
        alarm.ring();
        alarm.wait(seen, None); // Would hang.
        let start = Instant::now();
        alarm.wait(alarm.rings(), Some(Duration::from_millis(50)));
        assert!(start.elapsed() >= Duration::from_millis(50));
    }

    #[test]
    fn retries_slow_down_up_to_a_limit() {
        let mut retry = Retry::default();
        let waits: Vec<_> = (0..8).map(|_| retry.next().as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);
    }
}
