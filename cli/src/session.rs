//! One conversation: connects the core to the relay.

use anyhow::{Context, Result, bail, ensure};
use tacita_core::address::{QueueAddress, QueueId};
use tacita_core::content::Content;
use tacita_core::delivery::{EnvelopeId, Inbox, Outbox};
use tacita_core::device::{ConversationId, Device, Identity};
use tacita_core::invite::Invite;
use tacita_core::mailbox::{Destination, Mailbox};

use crate::relay::{ReadKey, Relay};

/// Longest text accepted, so that the envelope fits the relay's limit.
const MAX_TEXT: usize = 32 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// The other side joined. People should compare identities.
    Connected(Identity),
    Text(String),
}

pub struct Session {
    device: Device,
    relay: Relay,
    mailbox: Mailbox,
    read_key: ReadKey,
    outbox: Outbox,
    inbox: Inbox,
    conversation: Option<ConversationId>,
    peer: Option<Destination>,
}

impl Session {
    fn new(relay: Relay) -> Result<Self> {
        let mailbox =
            Mailbox::new(relay.host()).context("write the relay as host:port, in lowercase")?;
        let read_key = ReadKey::random()?;
        relay
            .create_queue(mailbox.address().queue(), read_key)
            .context("cannot reach the relay")?;
        Ok(Self {
            device: Device::new()?,
            relay,
            mailbox,
            read_key,
            outbox: Outbox::new(),
            inbox: Inbox::new(),
            conversation: None,
            peer: None,
        })
    }

    /// Waits for someone to use the returned invite.
    pub fn invite(relay: Relay) -> Result<(Self, Invite)> {
        let mut session = Self::new(relay)?;
        let invite = Invite {
            destination: session.mailbox.destination()?,
            identity: session.device.identity(),
            key_package: session.device.key_package()?,
        };
        Ok((session, invite))
    }

    /// Starts the conversation that an invite offers.
    pub fn join(relay: Relay, invite: &Invite) -> Result<Self> {
        ensure_same_relay(&relay, invite.destination.address())?;
        let mut session = Self::new(relay)?;
        let (conversation, welcome) = session
            .device
            .start_conversation(&invite.identity, &invite.key_package)
            .context("the invite is not valid")?;
        session.outbox.push(&invite.destination, &welcome)?;
        session.conversation = Some(conversation);
        session.peer = Some(invite.destination.clone());

        // Sent encrypted, so the relay cannot read it.
        let reply_to = session.mailbox.destination()?;
        session.enqueue(&Content::ReplyAddress(reply_to))?;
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
        let queue = self.mailbox.address().queue();
        (self.relay.clone(), queue, self.read_key)
    }

    /// Encrypts a text and queues it. Call [`Session::flush`] to send it.
    pub fn write(&mut self, text: &str) -> Result<()> {
        ensure!(text.len() <= MAX_TEXT, "the message is too long");
        self.enqueue(&Content::Text(text.to_owned()))
    }

    fn enqueue(&mut self, content: &Content) -> Result<()> {
        let (Some(conversation), Some(to)) = (&self.conversation, &self.peer) else {
            bail!("nobody has joined yet");
        };
        let message = self.device.encrypt(conversation, &content.encode())?;
        self.outbox.push(to, &message)?;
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
        let message = self.mailbox.open(payload)?;
        let event = self.process(&message)?;
        self.inbox.mark_processed(id);
        Ok(event)
    }

    fn process(&mut self, message: &[u8]) -> Result<Option<Event>> {
        let Some(conversation) = &self.conversation else {
            self.conversation = Some(self.device.join(message)?);
            return Ok(None);
        };
        let plaintext = self.device.decrypt(conversation, message)?;
        match Content::decode(&plaintext)? {
            Content::Text(text) => Ok(Some(Event::Text(text))),
            // Accepted once, so a conversation cannot be moved elsewhere later.
            Content::ReplyAddress(destination) if self.peer.is_none() => {
                ensure_same_relay(&self.relay, destination.address())?;
                self.peer = Some(destination);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peer_cannot_move_the_conversation_elsewhere_later() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let relay = Relay::new(&listener.local_addr().unwrap().to_string());
        runtime.spawn(async { axum::serve(listener, tacita_relay::app()).await });

        let (mut alice, invite) = Session::invite(relay.clone()).unwrap();
        let mut bob = Session::join(relay.clone(), &invite).unwrap();
        let elsewhere = Mailbox::new(relay.host()).unwrap().destination().unwrap();
        bob.enqueue(&Content::ReplyAddress(elsewhere)).unwrap();

        let results: Vec<_> = bob
            .outbox
            .pending()
            .map(|envelope| alice.receive(envelope.id, &envelope.payload))
            .collect();
        assert!(matches!(results[0], Ok(None)));
        assert!(matches!(results[1], Ok(Some(Event::Connected(_)))));
        assert!(results[2].is_err());
        assert_eq!(alice.peer, Some(bob.mailbox.destination().unwrap()));
    }
}
