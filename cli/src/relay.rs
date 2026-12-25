//! Talks to the relay over HTTP. See ADR 0008.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use tacita_core::address::QueueId;
use tacita_core::delivery::{Envelope, EnvelopeId};
use ureq::Agent;

const MAX_PAYLOAD: u64 = 64 * 1024;

/// Proves ownership of a queue. The address alone only allows writing to it.
#[derive(Clone, Copy)]
pub struct ReadKey([u8; 16]);

impl ReadKey {
    pub fn random() -> Result<Self> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).context("no randomness available")?;
        Ok(Self(bytes))
    }
}

/// The device's own relay: the only host this program ever contacts (ADR 0007).
#[derive(Clone)]
pub struct Relay {
    /// Each agent keeps its own connections open. Using one connection both to
    /// read our queue and to write to a contact's would tell the relay that the
    /// two belong together.
    own_queue: Agent,
    contacts: Agent,
    host: String,
}

impl Relay {
    pub fn new(host: &str) -> Self {
        Self {
            own_queue: agent(),
            contacts: agent(),
            host: host.to_owned(),
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn create_queue(&self, queue: QueueId, key: ReadKey) -> Result<()> {
        let request = self.own_queue.put(self.url(queue));
        let response = request.header("Authorization", bearer(key)).send_empty()?;
        expect(response.status().as_u16(), &[200, 201])
    }

    pub fn deliver(&self, envelope: &Envelope) -> Result<()> {
        let url = self.envelope_url(envelope.to.queue(), envelope.id);
        let response = self.contacts.post(url).send(&envelope.payload)?;
        expect(response.status().as_u16(), &[202])
    }

    /// Waits up to 20 seconds for the oldest envelope, without removing it.
    pub fn fetch(&self, queue: QueueId, key: ReadKey) -> Result<Option<(EnvelopeId, Vec<u8>)>> {
        let request = self.own_queue.get(format!("{}?wait=20", self.url(queue)));
        let mut response = request.header("Authorization", bearer(key)).call()?;
        let status = response.status().as_u16();
        if status == 204 {
            return Ok(None);
        }
        expect(status, &[200])?;
        let id = response
            .headers()
            .get("envelope-id")
            .and_then(|value| value.to_str().ok())
            .filter(|text| text.len() == 32)
            .and_then(|text| u128::from_str_radix(text, 16).ok())
            .context("the relay sent no valid envelope id")?;
        let payload = response
            .body_mut()
            .with_config()
            .limit(MAX_PAYLOAD)
            .read_to_vec()?;
        Ok(Some((EnvelopeId::from_bytes(id.to_be_bytes()), payload)))
    }

    pub fn confirm(&self, queue: QueueId, key: ReadKey, envelope: EnvelopeId) -> Result<()> {
        let request = self.own_queue.delete(self.envelope_url(queue, envelope));
        let response = request.header("Authorization", bearer(key)).call()?;
        expect(response.status().as_u16(), &[204])
    }

    fn url(&self, queue: QueueId) -> String {
        format!("http://{}/q/{}", self.host, hex(queue.to_bytes()))
    }

    fn envelope_url(&self, queue: QueueId, envelope: EnvelopeId) -> String {
        format!("{}/{}", self.url(queue), hex(envelope.to_bytes()))
    }
}

fn agent() -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        // A redirect would reveal this device's IP address to another host.
        .max_redirects(0)
        .proxy(None)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent("tacita")
        .build()
        .new_agent()
}

fn expect(status: u16, allowed: &[u16]) -> Result<()> {
    if !allowed.contains(&status) {
        bail!("the relay answered with status {status}");
    }
    Ok(())
}

fn bearer(key: ReadKey) -> String {
    format!("Bearer {}", hex(key.0))
}

fn hex(bytes: [u8; 16]) -> String {
    format!("{:032x}", u128::from_be_bytes(bytes))
}
