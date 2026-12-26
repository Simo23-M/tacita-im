//! One conversation: connects the core to the relay.

use anyhow::{Context, Result, bail, ensure};
use tacita_core::address::QueueId;
use tacita_core::client::{Client, Event, Message};
use tacita_core::delivery::EnvelopeId;
use tacita_core::device::{ConversationId, Identity};
use tacita_core::invite::Invite;
use tacita_core::mailbox::ReadKey;

use crate::relay::Relay;

pub struct Session {
    client: Client,
    relay: Relay,
    queue: QueueId,
    read_key: ReadKey,
    conversation: Option<ConversationId>,
}

impl Session {
    /// Continues the conversation, or the wait for one, saved in the database.
    pub fn open(mut client: Client) -> Result<Self> {
        let mailbox = client
            .mailboxes()?
            .pop()
            .context("there is no conversation here yet: use `invite` or `join`")?;
        let relay = Relay::new(mailbox.address().relay());
        // The queue may be missing if the relay was restarted. If this fails, the
        // receiving thread tries again.
        let _ = relay.create_queue(mailbox.address().queue(), mailbox.read_key());
        Ok(Self {
            conversation: client.conversations()?.pop(),
            client,
            relay,
            queue: mailbox.address().queue(),
            read_key: mailbox.read_key(),
        })
    }

    /// Waits for someone to use the invite, see [`Session::pending_invite`].
    pub fn invite(mut client: Client, relay: &str) -> Result<Self> {
        ensure_ready(&mut client, relay)?;
        client.invite(relay).context(ADDRESS_HELP)?;
        Self::open(client)
    }

    /// Starts the conversation that an invite offers.
    pub fn join(mut client: Client, relay: &str, invite: &Invite) -> Result<Self> {
        ensure_ready(&mut client, relay)?;
        client.accept(invite, relay)?;
        Self::open(client)
    }

    /// The invite, until someone uses it.
    pub fn pending_invite(&mut self) -> Result<Option<Invite>> {
        Ok(self.client.invites()?.pop())
    }

    pub fn identity(&mut self) -> Result<Identity> {
        Ok(self.client.identity()?)
    }

    /// The other side, if someone has joined.
    pub fn peer(&mut self) -> Result<Option<Identity>> {
        Ok(match &self.conversation {
            Some(conversation) => Some(self.client.peer(conversation)?),
            None => None,
        })
    }

    pub fn history(&mut self, limit: u32) -> Result<Vec<Message>> {
        Ok(match &self.conversation {
            Some(conversation) => self.client.history(conversation, limit)?,
            None => Vec::new(),
        })
    }

    /// What a receiving thread needs to fetch envelopes.
    pub fn receiver(&self) -> (Relay, QueueId, ReadKey) {
        (self.relay.clone(), self.queue, self.read_key)
    }

    /// Encrypts a text and queues it. Call [`Session::flush`] to send it.
    pub fn write(&mut self, text: &str) -> Result<()> {
        let Some(conversation) = &self.conversation else {
            bail!("nobody has joined yet");
        };
        Ok(self.client.send(conversation, text)?)
    }

    pub fn unsent(&mut self) -> Result<usize> {
        Ok(self.client.unsent()?)
    }

    /// Sends what is waiting, in order. Stops at the first failure and keeps the
    /// rest for the next call.
    pub fn flush(&mut self) -> Result<()> {
        while let Some(envelope) = self.client.next_to_send()? {
            self.relay.deliver(&envelope)?;
            self.client.sent(envelope.id)?;
        }
        Ok(())
    }

    /// Processes an envelope. Confirm it to the relay only if the result is `Ok`,
    /// see [`Client::receive`].
    pub fn receive(&mut self, id: EnvelopeId, payload: &[u8]) -> Result<Option<Event>> {
        let event = self.client.receive(self.queue, id, payload)?;
        if self.conversation.is_none() {
            self.conversation = self.client.conversations()?.pop();
        }
        Ok(event)
    }
}

const ADDRESS_HELP: &str = "write the relay as host:port, in lowercase";

/// Checks what could go wrong before anything is saved.
fn ensure_ready(client: &mut Client, relay: &str) -> Result<()> {
    ensure!(
        client.mailboxes()?.is_empty(),
        "there is already a conversation here: use `open`, or another folder with --data"
    );
    Relay::new(relay)
        .check()
        .with_context(|| format!("cannot reach the relay: {ADDRESS_HELP}"))
}
