//! A store-and-forward relay for opaque envelopes. See ADR 0008 and, for
//! the encryption of connections, [`tls`].
//!
//! It keeps everything in memory, never opens a payload, and must never log IP
//! addresses, queue ids or keys.

pub mod tls;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderName, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use subtle::ConstantTimeEq;
use tokio::sync::Notify;

pub const MAX_PAYLOAD: usize = 64 * 1024;
pub const MAX_QUEUE_LEN: usize = 256;
const MAX_QUEUES: usize = 10_000;
const MAX_TOTAL_BYTES: usize = 256 * 1024 * 1024;
const MAX_WAIT: Duration = Duration::from_secs(30);

type Id = [u8; 16];

struct Queue {
    /// Only the owner may read or delete. Knowing the address allows writing.
    read_key: Id,
    envelopes: VecDeque<(Id, Bytes)>,
    arrived: Arc<Notify>,
}

#[derive(Default)]
struct Store {
    queues: HashMap<Id, Queue>,
    total_bytes: usize,
}

#[derive(Clone, Default)]
struct Relay(Arc<Mutex<Store>>);

impl Relay {
    fn store(&self) -> MutexGuard<'_, Store> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Store {
    /// A wrong key and a missing queue look the same from outside.
    fn owned(&mut self, id: &Id, headers: &HeaderMap) -> Result<&mut Queue, StatusCode> {
        let key = read_key(headers)?;
        self.queues
            .get_mut(id)
            .filter(|queue| bool::from(queue.read_key.ct_eq(&key)))
            .ok_or(StatusCode::NOT_FOUND)
    }
}

/// The relay's behaviour. Serve it through a [`tls::TlsListener`]: requests carry
/// queue ids and read keys.
pub fn app() -> Router {
    Router::new()
        .route("/q/{queue}", get(fetch).put(create))
        .route("/q/{queue}/{envelope}", post(deliver))
        .route("/q/{queue}/{envelope}", delete(confirm))
        .layer(DefaultBodyLimit::max(MAX_PAYLOAD))
        .with_state(Relay::default())
}

/// Creates a queue. Repeating the call with the same key is harmless.
async fn create(
    State(relay): State<Relay>,
    Path(queue): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let id = parse_id(&queue)?;
    let read_key = read_key(&headers)?;
    let mut store = relay.store();
    if let Some(existing) = store.queues.get(&id) {
        return if bool::from(existing.read_key.ct_eq(&read_key)) {
            Ok(StatusCode::OK)
        } else {
            Err(StatusCode::CONFLICT)
        };
    }
    if store.queues.len() >= MAX_QUEUES {
        return Err(StatusCode::INSUFFICIENT_STORAGE);
    }
    store.queues.insert(
        id,
        Queue {
            read_key,
            envelopes: VecDeque::new(),
            arrived: Arc::default(),
        },
    );
    Ok(StatusCode::CREATED)
}

/// Stores an envelope. Repeating it while it is still queued has no effect.
async fn deliver(
    State(relay): State<Relay>,
    Path((queue, envelope)): Path<(String, String)>,
    payload: Bytes,
) -> Result<StatusCode, StatusCode> {
    let (queue, envelope) = (parse_id(&queue)?, parse_id(&envelope)?);
    let mut store = relay.store();
    let total = store.total_bytes + payload.len();
    let queue = store.queues.get_mut(&queue).ok_or(StatusCode::NOT_FOUND)?;
    if queue.envelopes.iter().any(|(id, _)| *id == envelope) {
        return Ok(StatusCode::ACCEPTED);
    }
    if queue.envelopes.len() >= MAX_QUEUE_LEN || total > MAX_TOTAL_BYTES {
        return Err(StatusCode::INSUFFICIENT_STORAGE);
    }
    queue.envelopes.push_back((envelope, payload));
    queue.arrived.notify_one();
    store.total_bytes = total;
    Ok(StatusCode::ACCEPTED)
}

#[derive(serde::Deserialize)]
struct Wait {
    /// How many seconds to wait for an envelope if there is none.
    #[serde(default)]
    wait: u64,
}

/// Returns the oldest envelope without removing it, or 204 if there is none.
async fn fetch(
    State(relay): State<Relay>,
    Path(queue): Path<String>,
    Query(Wait { wait }): Query<Wait>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let id = parse_id(&queue)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(wait).min(MAX_WAIT);
    loop {
        let arrived = {
            let mut store = relay.store();
            let queue = store.owned(&id, &headers)?;
            if let Some((envelope, payload)) = queue.envelopes.front() {
                let name = HeaderName::from_static("envelope-id");
                return Ok(([(name, hex(envelope))], payload.clone()).into_response());
            }
            queue.arrived.clone()
        };
        // `notify_one` leaves a permit, so an arrival just before this is not missed.
        if tokio::time::timeout_at(deadline, arrived.notified())
            .await
            .is_err()
        {
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
    }
}

/// Deletes an envelope that its recipient has processed.
async fn confirm(
    State(relay): State<Relay>,
    Path((queue, envelope)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let (queue, envelope) = (parse_id(&queue)?, parse_id(&envelope)?);
    let mut store = relay.store();
    let envelopes = &mut store.owned(&queue, &headers)?.envelopes;
    if let Some(index) = envelopes.iter().position(|(id, _)| *id == envelope) {
        let freed = envelopes.remove(index).map_or(0, |(_, p)| p.len());
        store.total_bytes -= freed;
    }
    Ok(StatusCode::NO_CONTENT)
}

fn read_key(headers: &HeaderMap) -> Result<Id, StatusCode> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "))
        .and_then(|key| parse_id(key).ok())
        .ok_or(StatusCode::UNAUTHORIZED)
}

fn parse_id(text: &str) -> Result<Id, StatusCode> {
    let valid = text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !valid {
        return Err(StatusCode::BAD_REQUEST);
    }
    u128::from_str_radix(text, 16)
        .map(u128::to_be_bytes)
        .map_err(|_| StatusCode::BAD_REQUEST)
}

fn hex(id: &Id) -> String {
    format!("{:032x}", u128::from_be_bytes(*id))
}
