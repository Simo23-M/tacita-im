//! Step 2: surviving a bad connection.
//!
//! The network may lose, repeat or reorder envelopes. The sender keeps each one
//! until the relay confirms it, and the recipient ignores repeats. Both live in
//! memory for now; saving them to disk comes later.

#![allow(dead_code, unused_variables)] // Remove once this step is implemented.

use std::collections::{HashSet, VecDeque};

use crate::Result;
use crate::address::QueueAddress;

/// Random, chosen by the sender. The same envelope keeps its id when resent.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct EnvelopeId([u8; 16]);

impl EnvelopeId {
    pub fn random() -> Result<Self> {
        todo!("step 2: like QueueId::random")
    }

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

/// What a relay handles: an opaque payload and where it goes.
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

    /// Queues a payload and returns the id it was given.
    pub fn push(&mut self, to: QueueAddress, payload: Vec<u8>) -> Result<EnvelopeId> {
        todo!("step 2")
    }

    /// Everything still to be sent, oldest first. Sending does not remove an
    /// envelope: only [`Outbox::confirm`] does.
    pub fn pending(&self) -> impl Iterator<Item = &Envelope> {
        self.pending.iter()
    }

    /// Forgets a delivered envelope. Returns `false` if the id is not pending,
    /// which is normal when a confirmation arrives twice.
    pub fn confirm(&mut self, id: EnvelopeId) -> bool {
        todo!("step 2")
    }
}

/// Remembers what was already received.
#[derive(Default)]
pub struct Inbox {
    seen: HashSet<EnvelopeId>,
}

impl Inbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether this envelope was already processed.
    pub fn is_duplicate(&self, id: EnvelopeId) -> bool {
        todo!("step 2")
    }

    /// Records an envelope. Call it only after processing succeeded, or a crash
    /// in between would lose the message.
    pub fn mark_processed(&mut self, id: EnvelopeId) {
        todo!("step 2")
    }
}
