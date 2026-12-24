//! Step 1: where to deliver a message.
//!
//! An address looks like `tacita://relay.example/q/<32 hex digits>`. The relay is
//! always part of it, so that third-party relays can be added later (ADR 0004).

#![allow(unused_variables)] // Remove once this step is implemented.

use std::fmt;
use std::str::FromStr;

use crate::{Error, Result};

/// A random queue name. It must be impossible to guess and must not be derived
/// from anything about its owner.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueueId([u8; 16]);

impl QueueId {
    /// Creates an unpredictable id from the operating system's randomness.
    pub fn random() -> Result<Self> {
        todo!("step 1: fill 16 bytes with getrandom::fill")
    }

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

/// Hides the value, so that it cannot leak through a log.
impl fmt::Debug for QueueId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("QueueId(..)")
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct QueueAddress {
    relay: String,
    queue: QueueId,
}

impl QueueAddress {
    /// `relay` is a lowercase host name with an optional port, such as
    /// `relay.example` or `localhost:8080`. Anything else is
    /// [`Error::InvalidAddress`].
    pub fn new(relay: &str, queue: QueueId) -> Result<Self> {
        todo!("step 1: validate the relay")
    }

    pub fn relay(&self) -> &str {
        &self.relay
    }

    pub fn queue(&self) -> QueueId {
        self.queue
    }
}

/// Writes the address in the form that [`FromStr`] reads.
impl fmt::Display for QueueAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!("step 1: write tacita://<relay>/q/<lowercase hex>")
    }
}

/// Accepts only the exact form that `Display` writes, so that each address has
/// a single spelling. The input comes from strangers: it must never panic.
impl FromStr for QueueAddress {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        todo!("step 1: parse the address")
    }
}
