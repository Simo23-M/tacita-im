//! Talks to the relay over HTTPS. See ADR 0008.

use std::time::Duration;

use tacita_core::address::{QueueId, RelayAddress};
use tacita_core::client::nickname::{Claim, Leaving};
use tacita_core::client::recovery::{Forgetting, Saving};
use tacita_core::delivery::{Envelope, EnvelopeId};
use tacita_core::mailbox::ReadKey;
use tacita_core::media::{EraseKey, PartId};
use tacita_core::nickname::{NameId, NameKey};
use ureq::http::Response;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{Connector as _, TcpConnector};
use ureq::{Agent, Body};

use crate::tls::{TlsConnector, WRONG_KEY};

const MAX_PAYLOAD: u64 = 64 * 1024;
/// What a nickname leads to.
const MAX_NAME: u64 = 1024;
/// The same as the relay accepts.
const MAX_PART: u64 = 512 * 1024 + 64;

const TIMEOUT: Duration = Duration::from_secs(30);
/// For a part of a file, on a slow network.
const PART_TIMEOUT: Duration = Duration::from_secs(3 * 60);
/// How long a fetch may last beyond the time it was asked to wait.
const FETCH_MARGIN: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot reach the relay: {0}")]
    Unreachable(ureq::Error),
    /// Something else is answering in the relay's place.
    #[error("{WRONG_KEY}")]
    WrongKey,
    /// From before groups (ADR 0022), files (ADR 0024) or nicknames (ADR 0040) existed.
    #[error("the relay must be updated before it can be used for this")]
    TooOld,
    #[error("someone else has this nickname")]
    Taken,
    #[error("the relay does not know the queue")]
    NoQueue,
    /// This device, or others with the same IP address, asked for too much.
    #[error("too much for this relay at the moment, it will be tried again later")]
    TooMuch,
    #[error("the relay answered with status {0}")]
    Refused(u16),
    #[error("the relay sent an answer that makes no sense")]
    Malformed,
}

impl Error {
    /// Whether the relay is there and said no.
    pub fn is_refusal(&self) -> bool {
        matches!(
            self,
            Self::NoQueue | Self::TooMuch | Self::TooOld | Self::Taken | Self::Refused(_)
        )
    }
}

impl From<ureq::Error> for Error {
    fn from(error: ureq::Error) -> Self {
        match error {
            ureq::Error::Tls(WRONG_KEY) => Self::WrongKey,
            error => Self::Unreachable(error),
        }
    }
}

/// A connection to the device's own relay, the only host ever contacted (ADR 0007).
///
/// Use each one for a single queue. The relay sees which requests arrive together,
/// so sharing it would show that two queues belong to the same person (ADR 0009).
pub struct Connection {
    agent: Agent,
    host: String,
}

impl Connection {
    pub fn new(relay: &RelayAddress) -> Self {
        Self {
            agent: agent(relay),
            host: relay.host().to_owned(),
        }
    }

    /// Fails if the relay does not answer, or is not the one in the address.
    pub fn check(&self) -> Result<(), Error> {
        self.agent.get(format!("https://{}/", self.host)).call()?;
        Ok(())
    }

    pub fn create_queue(&self, queue: QueueId, key: ReadKey) -> Result<(), Error> {
        let request = self.agent.put(self.url(queue));
        let response = request.header("Authorization", bearer(key)).send_empty()?;
        expect(response.status().as_u16(), &[200, 201])
    }

    pub fn deliver(&self, envelope: &Envelope) -> Result<(), Error> {
        let url = self.envelope_url(envelope.to.queue(), envelope.id);
        let response = self.agent.post(url).send(&envelope.payload)?;
        expect(response.status().as_u16(), &[202])
    }

    /// Waits up to `wait` for the oldest envelope. Does not remove it.
    pub fn fetch(
        &self,
        queue: QueueId,
        key: ReadKey,
        wait: Duration,
    ) -> Result<Option<(EnvelopeId, Vec<u8>)>, Error> {
        let url = format!("{}?wait={}", self.url(queue), wait.as_secs());
        let request = self.agent.get(url).header("Authorization", bearer(key));
        let request = request
            .config()
            .timeout_global(Some(wait + FETCH_MARGIN))
            .build();
        let response = request.call()?;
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
            .ok_or(Error::Malformed)?;
        let payload = read_body(response, MAX_PAYLOAD)?;
        Ok(Some((EnvelopeId::from_bytes(id.to_be_bytes()), payload)))
    }

    pub fn confirm(&self, queue: QueueId, key: ReadKey, envelope: EnvelopeId) -> Result<(), Error> {
        let request = self.agent.delete(self.envelope_url(queue, envelope));
        let response = request.header("Authorization", bearer(key)).call()?;
        expect(response.status().as_u16(), &[204])
    }

    /// Also succeeds if there is no such queue. Relays from before this request
    /// existed answer 405, and delete the queue when nobody uses it (ADR 0012).
    pub fn delete_queue(&self, queue: QueueId, key: ReadKey) -> Result<(), Error> {
        let request = self.agent.delete(self.url(queue));
        let response = request.header("Authorization", bearer(key)).call()?;
        expect(response.status().as_u16(), &[204, 404, 405])
    }

    /// Fails if the relay does not answer, or has no slots.
    pub fn check_slots(&self) -> Result<(), Error> {
        self.check_for("s")
    }

    /// Fails if the relay does not answer, or does not take files.
    pub fn check_files(&self) -> Result<(), Error> {
        self.check_for("f")
    }

    /// Fails if the relay does not answer, or does not keep nicknames.
    pub fn check_names(&self) -> Result<(), Error> {
        self.check_for("n")
    }

    fn check_for(&self, what: &str) -> Result<(), Error> {
        // Relays that have it refuse such an id. For the others nothing is there.
        let url = format!("https://{}/{what}/none", self.host);
        match self.agent.get(url).call()?.status().as_u16() {
            404 => Err(Error::TooOld),
            _ => Ok(()),
        }
    }

    /// Writes `payload` in a slot, unless something is there already. Returns what the
    /// slot holds now.
    pub fn claim_slot(&self, slot: QueueId, payload: &[u8]) -> Result<Vec<u8>, Error> {
        let response = self.agent.put(self.slot_url(slot)).send(payload)?;
        match response.status().as_u16() {
            409 => read_body(response, MAX_PAYLOAD),
            status => expect(status, &[200, 201]).map(|()| payload.to_vec()),
        }
    }

    /// What a slot holds, or `None` if nobody has written it.
    pub fn read_slot(&self, slot: QueueId) -> Result<Option<Vec<u8>>, Error> {
        let response = self.agent.get(self.slot_url(slot)).call()?;
        match response.status().as_u16() {
            404 => Ok(None),
            status => {
                expect(status, &[200])?;
                read_body(response, MAX_PAYLOAD).map(Some)
            }
        }
    }

    /// Leaves a part of a file on the relay. `key` allows erasing it.
    pub fn send_part(&self, part: PartId, key: EraseKey, payload: &[u8]) -> Result<(), Error> {
        let request = self.agent.put(self.part_url(part));
        let request = request.header("Authorization", erase_with(key));
        let request = request.config().timeout_global(Some(PART_TIMEOUT)).build();
        match request.send(payload)?.status().as_u16() {
            404 => Err(Error::TooOld),
            status => expect(status, &[200, 201]),
        }
    }

    /// A part of a file, or `None` if the relay does not have it.
    pub fn fetch_part(&self, part: PartId) -> Result<Option<Vec<u8>>, Error> {
        let request = self.agent.get(self.part_url(part));
        let request = request.config().timeout_global(Some(PART_TIMEOUT)).build();
        let response = request.call()?;
        match response.status().as_u16() {
            404 => Ok(None),
            status => {
                expect(status, &[200])?;
                read_body(response, MAX_PART).map(Some)
            }
        }
    }

    /// Also succeeds if there is no such part.
    pub fn erase_part(&self, part: PartId, key: EraseKey) -> Result<(), Error> {
        let request = self.agent.delete(self.part_url(part));
        let response = request.header("Authorization", erase_with(key)).call()?;
        expect(response.status().as_u16(), &[204, 404])
    }

    /// Takes a nickname, or says again that it is ours and where it leads.
    pub fn take_name(&self, claim: &Claim) -> Result<(), Error> {
        self.hold(claim.id, (claim.key, claim.next), &claim.record)
    }

    /// The same for the backup of a user, which for the relay is a nickname like any other.
    pub fn save_recovery(&self, saving: &Saving) -> Result<(), Error> {
        self.hold(saving.place, (saving.key, saving.next), &saving.record)
    }

    fn hold(&self, id: NameId, keys: (NameKey, NameKey), record: &[u8]) -> Result<(), Error> {
        let request = self.agent.put(self.name_url(id));
        let request = request
            .header("Authorization", hold_with(keys.0))
            .header("Next-Key", hex(keys.1.to_bytes()));
        match request.send(record)?.status().as_u16() {
            404 => Err(Error::TooOld),
            409 => Err(Error::Taken),
            status => expect(status, &[200, 201]),
        }
    }

    /// What a nickname leads to, or `None` if nobody has it.
    pub fn find_name(&self, name: NameId) -> Result<Option<Vec<u8>>, Error> {
        let response = self.agent.get(self.name_url(name)).call()?;
        match response.status().as_u16() {
            404 => Ok(None),
            status => {
                expect(status, &[200])?;
                read_body(response, MAX_NAME).map(Some)
            }
        }
    }

    /// Also succeeds if it is not ours any more.
    pub fn leave_name(&self, leaving: &Leaving) -> Result<(), Error> {
        self.leave(leaving.id, leaving.key)
    }

    pub fn forget_recovery(&self, forgetting: &Forgetting) -> Result<(), Error> {
        self.leave(forgetting.place, forgetting.key)
    }

    fn leave(&self, id: NameId, key: NameKey) -> Result<(), Error> {
        let request = self.agent.delete(self.name_url(id));
        let response = request.header("Authorization", hold_with(key)).call()?;
        expect(response.status().as_u16(), &[204, 404])
    }

    fn name_url(&self, name: NameId) -> String {
        format!("https://{}/n/{}", self.host, hex(name.to_bytes()))
    }

    fn part_url(&self, part: PartId) -> String {
        format!("https://{}/f/{}", self.host, hex(part.to_bytes()))
    }

    fn slot_url(&self, slot: QueueId) -> String {
        format!("https://{}/s/{}", self.host, hex(slot.to_bytes()))
    }

    fn url(&self, queue: QueueId) -> String {
        format!("https://{}/q/{}", self.host, hex(queue.to_bytes()))
    }

    fn envelope_url(&self, queue: QueueId, envelope: EnvelopeId) -> String {
        format!("{}/{}", self.url(queue), hex(envelope.to_bytes()))
    }
}

fn agent(relay: &RelayAddress) -> Agent {
    let config = Agent::config_builder()
        .https_only(true)
        .http_status_as_error(false)
        // A redirect would reveal this device's IP address to another host.
        .max_redirects(0)
        .proxy(None)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(TIMEOUT))
        .user_agent("tacita")
        .build();
    let connector = ().chain(TcpConnector::default()).chain(TlsConnector::new(relay));
    Agent::with_parts(config, connector, DefaultResolver::default())
}

fn read_body(mut response: Response<Body>, limit: u64) -> Result<Vec<u8>, Error> {
    let body = response.body_mut().with_config().limit(limit);
    Ok(body.read_to_vec()?)
}

fn expect(status: u16, allowed: &[u16]) -> Result<(), Error> {
    match status {
        _ if allowed.contains(&status) => Ok(()),
        404 => Err(Error::NoQueue),
        429 => Err(Error::TooMuch),
        _ => Err(Error::Refused(status)),
    }
}

fn erase_with(key: EraseKey) -> String {
    format!("Bearer {}", hex(key.to_bytes()))
}

fn hold_with(key: NameKey) -> String {
    format!("Bearer {}", hex(key.to_bytes()))
}

fn bearer(key: ReadKey) -> String {
    format!("Bearer {}", hex(key.to_bytes()))
}

fn hex(bytes: [u8; 16]) -> String {
    format!("{:032x}", u128::from_be_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Otherwise one chat would hold up all the others.
    #[test]
    fn a_relay_that_answers_no_is_not_out_of_reach() {
        for error in [Error::TooMuch, Error::NoQueue, Error::TooOld] {
            assert!(error.is_refusal());
        }
        assert!(!Error::WrongKey.is_refusal());
    }
}
