//! One conversation: connects the core to the relay.

use anyhow::{Context, Result, bail, ensure};
use tacita_core::address::{QueueAddress, QueueId};
use tacita_core::delivery::{EnvelopeId, Inbox, Outbox};
use tacita_core::device::{ConversationId, Device, Identity};
use tacita_core::invite::Invite;

use crate::relay::{ReadKey, Relay};

/// Longest text accepted, so that the envelope fits the relay's limit.
const MAX_TEXT: usize = 32 * 1024;

/// What the first byte of a decrypted message means.
const TEXT: u8 = 0;
const REPLY_ADDRESS: u8 = 1;

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// The other side joined. People should compare identities.
    Connected(Identity),
    Text(String),
}

pub struct Session {
    device: Device,
    relay: Relay,
    address: QueueAddress,
    read_key: ReadKey,
    outbox: Outbox,
    inbox: Inbox,
    conversation: Option<ConversationId>,
    peer_address: Option<QueueAddress>,
}

impl Session {
    fn new(relay: Relay) -> Result<Self> {
        let address = QueueAddress::new(relay.host(), QueueId::random()?)
            .context("write the relay as host:port, in lowercase")?;
        let read_key = ReadKey::random()?;
        relay
            .create_queue(address.queue(), read_key)
            .context("cannot reach the relay")?;
        Ok(Self {
            device: Device::new()?,
            relay,
            address,
            read_key,
            outbox: Outbox::new(),
            inbox: Inbox::new(),
            conversation: None,
            peer_address: None,
        })
    }

    /// Waits for someone to use the returned invite.
    pub fn invite(relay: Relay) -> Result<(Self, Invite)> {
        let mut session = Self::new(relay)?;
        let invite = Invite {
            address: session.address.clone(),
            identity: session.device.identity(),
            key_package: session.device.key_package()?,
        };
        Ok((session, invite))
    }

    /// Starts the conversation that an invite offers.
    pub fn join(relay: Relay, invite: &Invite) -> Result<Self> {
        ensure_same_relay(&relay, &invite.address)?;
        let mut session = Self::new(relay)?;
        let (conversation, welcome) = session
            .device
            .start_conversation(&invite.identity, &invite.key_package)
            .context("the invite is not valid")?;
        session.outbox.push(invite.address.clone(), welcome)?;
        session.conversation = Some(conversation);
        session.peer_address = Some(invite.address.clone());

        // Sent encrypted, so the relay is not told that the two queues are related.
        let reply_to = session.address.to_string();
        session.enqueue(REPLY_ADDRESS, reply_to.as_bytes())?;
        Ok(session)
    }

    pub fn identity(&self) -> Identity {
        self.device.identity()
    }

    pub fn peer(&self) -> Option<Identity> {
        self.device.peer(self.conversation.as_ref()?).ok()
    }

    /// What a receiving thread needs to fetch envelopes.
    pub fn receiver(&self) -> (Relay, QueueId, ReadKey) {
        (self.relay.clone(), self.address.queue(), self.read_key)
    }

    /// Encrypts a text and queues it. Call [`Session::flush`] to send it.
    pub fn write(&mut self, text: &str) -> Result<()> {
        ensure!(text.len() <= MAX_TEXT, "the message is too long");
        self.enqueue(TEXT, text.as_bytes())
    }

    fn enqueue(&mut self, kind: u8, content: &[u8]) -> Result<()> {
        let (Some(conversation), Some(to)) = (&self.conversation, &self.peer_address) else {
            bail!("nobody has joined yet");
        };
        let mut plaintext = vec![kind];
        plaintext.extend_from_slice(content);
        let payload = self.device.encrypt(conversation, &plaintext)?;
        self.outbox.push(to.clone(), payload)?;
        Ok(())
    }

    pub fn unsent(&self) -> usize {
        self.outbox.pending().count()
    }

    /// Sends what is waiting, in order. Stops at the first failure and keeps the
    /// rest for the next call.
    pub fn flush(&mut self) -> Result<()> {
        loop {
            let next = self.outbox.pending().next().cloned();
            let Some(envelope) = next else {
                return Ok(());
            };
            self.relay.deliver(&envelope)?;
            self.outbox.confirm(envelope.id);
        }
    }

    /// Processes an envelope. Whatever the result, it can then be confirmed to
    /// the relay: an envelope that is rejected now will never become valid.
    pub fn receive(&mut self, id: EnvelopeId, payload: &[u8]) -> Result<Option<Event>> {
        if self.inbox.is_duplicate(id) {
            return Ok(None);
        }
        let event = self.process(payload)?;
        self.inbox.mark_processed(id);
        Ok(event)
    }

    fn process(&mut self, payload: &[u8]) -> Result<Option<Event>> {
        let Some(conversation) = &self.conversation else {
            self.conversation = Some(self.device.join(payload)?);
            return Ok(None);
        };
        let plaintext = self.device.decrypt(conversation, payload)?;
        let (kind, content) = plaintext.split_first().context("empty message")?;
        let content = std::str::from_utf8(content)?;
        match *kind {
            TEXT => Ok(Some(Event::Text(content.to_owned()))),
            // Accepted once, so a conversation cannot be moved elsewhere later.
            REPLY_ADDRESS if self.peer_address.is_none() => {
                let address: QueueAddress = content.parse()?;
                ensure_same_relay(&self.relay, &address)?;
                self.peer_address = Some(address);
                Ok(Some(Event::Connected(self.device.peer(conversation)?)))
            }
            _ => bail!("unexpected message"),
        }
    }
}

/// Contacting another relay would reveal this device's IP address to it. Until
/// relays can forward messages, both sides must use the same one (ADR 0007).
fn ensure_same_relay(relay: &Relay, address: &QueueAddress) -> Result<()> {
    ensure!(
        relay.host() == address.relay(),
        "the other side uses a different relay, which is not supported yet"
    );
    Ok(())
}
