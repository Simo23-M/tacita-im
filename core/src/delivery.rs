//! Surviving a bad connection.
//!
//! The network may lose, repeat or reorder envelopes. The sender keeps each one
//! until the relay confirms it, and the recipient ignores repeats. Both live in
//! memory for now; saving them to disk comes later.

use std::collections::{HashSet, VecDeque};

use crate::Result;
use crate::address::QueueAddress;
use crate::mailbox::Destination;
use crate::random::random_bytes;

/// How many received ids an [`Inbox`] remembers. Repeats arrive soon after the
/// original, and MLS rejects an older one anyway, so forgetting is safe. Without
/// a limit a stranger could fill the memory.
const REMEMBERED_IDS: usize = 4096;

/// Random, chosen by the sender. The same envelope keeps its id when resent.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct EnvelopeId([u8; 16]);

impl EnvelopeId {
    pub fn random() -> Result<Self> {
        random_bytes().map(Self)
    }

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

/// What a relay handles: where it goes and a payload it cannot read.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Envelope {
    pub id: EnvelopeId,
    pub to: QueueAddress,
    pub payload: Vec<u8>,
}

/// Envelopes waiting for the relay's confirmation, oldest first.
#[derive(Default)]
pub struct Outbox {
    pending: VecDeque<Envelope>,
}

impl Outbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seals a message, queues it and returns the id it was given. Sealing happens
    /// here so that nothing can leave the device without it.
    pub fn push(&mut self, to: &Destination, message: &[u8]) -> Result<EnvelopeId> {
        let id = EnvelopeId::random()?;
        self.pending.push_back(Envelope {
            id,
            to: to.address().clone(),
            payload: to.seal(message)?,
        });
        Ok(id)
    }

    /// Everything still to be sent, oldest first. Sending does not remove an
    /// envelope: only [`Outbox::confirm`] does.
    pub fn pending(&self) -> impl Iterator<Item = &Envelope> {
        self.pending.iter()
    }

    /// Forgets a delivered envelope. Returns `false` if the id is not pending,
    /// which is normal when a confirmation arrives twice.
    pub fn confirm(&mut self, id: EnvelopeId) -> bool {
        let position = self.pending.iter().position(|envelope| envelope.id == id);
        position
            .and_then(|index| self.pending.remove(index))
            .is_some()
    }
}

/// Remembers what was received recently.
#[derive(Default)]
pub struct Inbox {
    /// For fast lookups. Always holds the same ids as `oldest_first`.
    seen: HashSet<EnvelopeId>,
    /// For knowing which id to forget.
    oldest_first: VecDeque<EnvelopeId>,
}

impl Inbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether this envelope was already processed.
    pub fn is_duplicate(&self, id: EnvelopeId) -> bool {
        self.seen.contains(&id)
    }

    /// Records an envelope. Call it only after processing succeeded, or a crash
    /// in between would lose the message.
    pub fn mark_processed(&mut self, id: EnvelopeId) {
        if !self.seen.insert(id) {
            return;
        }
        self.oldest_first.push_back(id);
        if self.oldest_first.len() > REMEMBERED_IDS
            && let Some(oldest) = self.oldest_first.pop_front()
        {
            self.seen.remove(&oldest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inbox_forgets_the_oldest_id_when_full() {
        let id = |n: usize| EnvelopeId::from_bytes((n as u128).to_be_bytes());
        let mut inbox = Inbox::new();
        for n in 0..REMEMBERED_IDS {
            inbox.mark_processed(id(n));
        }
        // Marking twice must not use up a second place.
        inbox.mark_processed(id(0));
        assert!(inbox.is_duplicate(id(0)));

        inbox.mark_processed(id(REMEMBERED_IDS));
        assert!(!inbox.is_duplicate(id(0)));
        assert!(inbox.is_duplicate(id(1)));
        assert!(inbox.is_duplicate(id(REMEMBERED_IDS)));
        assert_eq!(inbox.seen.len(), inbox.oldest_first.len());
    }
}
