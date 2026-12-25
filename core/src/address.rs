//! Where to deliver a message.
//!
//! An address looks like `tacita://relay.example/q/<32 hex digits>`. The relay is
//! always part of it, so that third-party relays can be added later (ADR 0004).

use std::fmt;
use std::str::FromStr;

use crate::random::random_bytes;
use crate::{Error, Result, hex};

const SCHEME: &str = "tacita://";
const QUEUE_PATH: &str = "/q/";

/// Limits set by DNS.
const MAX_HOST_LEN: usize = 253;
const MAX_LABEL_LEN: usize = 63;

/// A random 128-bit queue name. It must be impossible to guess and must not be derived
/// from anything about its owner.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueueId([u8; 16]);

impl QueueId {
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
    /// `relay` is a lowercase host name or IPv4 address with an optional port,
    /// such as `relay.example` or `localhost:8080`. Anything else is
    /// [`Error::InvalidAddress`].
    pub fn new(relay: &str, queue: QueueId) -> Result<Self> {
        if !is_valid_relay(relay) {
            return Err(Error::InvalidAddress);
        }
        Ok(Self {
            relay: relay.to_owned(),
            queue,
        })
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
        write!(f, "{SCHEME}{}{QUEUE_PATH}", self.relay)?;
        hex::write(f, &self.queue.0)
    }
}

/// Accepts only the exact form that `Display` writes, so that each address has
/// a single spelling.
impl FromStr for QueueAddress {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let (relay, queue) = text
            .strip_prefix(SCHEME)
            .and_then(|rest| rest.split_once(QUEUE_PATH))
            .ok_or(Error::InvalidAddress)?;
        let queue = hex::read(queue)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(Error::InvalidAddress)?;
        Self::new(relay, QueueId(queue))
    }
}

fn is_valid_relay(relay: &str) -> bool {
    match relay.split_once(':') {
        Some((host, port)) => is_valid_host(host) && is_valid_port(port),
        None => is_valid_host(relay),
    }
}

fn is_valid_host(host: &str) -> bool {
    host.len() <= MAX_HOST_LEN && host.split('.').all(is_valid_label)
}

fn is_valid_label(label: &str) -> bool {
    (1..=MAX_LABEL_LEN).contains(&label.len())
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

/// 1 to 65535, without a sign or leading zeros.
fn is_valid_port(port: &str) -> bool {
    port.starts_with(|c: char| matches!(c, '1'..='9')) && port.parse::<u16>().is_ok()
}
