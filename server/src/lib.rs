//! A store-and-forward relay for opaque envelopes. See ADR 0008, ADR 0012 and, for
//! the encryption of connections, [`tls`].
//!
//! It never opens a payload, and must never log IP addresses, queue ids or keys.

pub mod store;
pub mod tls;

use std::collections::HashMap;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderName, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use tokio::sync::Notify;

use store::{Error, Id, Store, today};

pub const MAX_PAYLOAD: usize = 64 * 1024;
/// Long, so that a phone can sleep between two requests. Connections that stay silent
/// for longer are often cut by routers and mobile networks.
const MAX_WAIT: Duration = Duration::from_secs(5 * 60);

#[derive(Clone)]
struct Relay {
    store: Arc<Mutex<Store>>,
    waiting: Waiting,
}

impl Relay {
    /// Runs `work` where waiting for the disk does not hold up other requests.
    async fn store<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Store) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, StatusCode> {
        let store = self.store.clone();
        let task = tokio::task::spawn_blocking(move || work(&mut lock(&store)));
        let result = task.await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        result.map_err(|error| match error {
            Error::NotFound => StatusCode::NOT_FOUND,
            Error::Taken => StatusCode::CONFLICT,
            Error::Full => StatusCode::INSUFFICIENT_STORAGE,
            Error::Database(error) => {
                // Only the kind of failure: no ids, keys or addresses.
                eprintln!("database error: {:?}", error.sqlite_error());
                StatusCode::INTERNAL_SERVER_ERROR
            }
        })
    }
}

/// The queues whose owners are waiting for an envelope right now.
#[derive(Clone, Default)]
struct Waiting(Arc<Mutex<HashMap<Id, Arc<Notify>>>>);

impl Waiting {
    fn join(&self, queue: Id) -> Waiter {
        let arrived = lock(&self.0).entry(queue).or_default().clone();
        Waiter {
            waiting: self.clone(),
            queue,
            arrived,
        }
    }

    fn wake(&self, queue: &Id) {
        if let Some(arrived) = lock(&self.0).get(queue) {
            // All of them: one may be a connection that the client has lost.
            arrived.notify_waiters();
        }
    }
}

struct Waiter {
    waiting: Waiting,
    queue: Id,
    arrived: Arc<Notify>,
}

/// Also runs when the client disconnects while waiting.
impl Drop for Waiter {
    fn drop(&mut self) {
        let mut waiting = lock(&self.waiting.0);
        // One reference is ours and one is in the map: nobody else is waiting.
        if Arc::strong_count(&self.arrived) == 2 {
            waiting.remove(&self.queue);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The relay's behaviour. Serve it through a [`tls::TlsListener`]: requests carry
/// queue ids and read keys.
pub fn app(store: Store) -> Router {
    Router::new()
        .route("/q/{queue}", get(fetch).put(create).delete(remove))
        .route("/q/{queue}/{envelope}", post(deliver))
        .route("/q/{queue}/{envelope}", delete(confirm))
        .layer(DefaultBodyLimit::max(MAX_PAYLOAD))
        .with_state(Relay {
            store: Arc::new(Mutex::new(store)),
            waiting: Waiting::default(),
        })
}

/// Creates a queue. Repeating the call with the same key is harmless.
async fn create(
    State(relay): State<Relay>,
    Path(queue): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let (queue, key) = (parse_id(&queue)?, read_key(&headers)?);
    let work = move |store: &mut Store| store.create(&queue, &key, today());
    let created = relay.store(work).await?;
    Ok(if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    })
}

/// Stores an envelope. Repeating it while it is still queued has no effect.
async fn deliver(
    State(relay): State<Relay>,
    Path((queue, envelope)): Path<(String, String)>,
    payload: Bytes,
) -> Result<StatusCode, StatusCode> {
    let (queue, envelope) = (parse_id(&queue)?, parse_id(&envelope)?);
    let work = move |store: &mut Store| store.deliver(&queue, &envelope, &payload, today());
    relay.store(work).await?;
    relay.waiting.wake(&queue);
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
    let (queue, key) = (parse_id(&queue)?, read_key(&headers)?);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(wait).min(MAX_WAIT);
    let waiter = relay.waiting.join(queue);
    loop {
        // Before looking, so that an arrival in between is not missed.
        let mut arrived = pin!(waiter.arrived.notified());
        arrived.as_mut().enable();
        let work = move |store: &mut Store| store.oldest(&queue, &key, today());
        if let Some((envelope, payload)) = relay.store(work).await? {
            let name = HeaderName::from_static("envelope-id");
            return Ok(([(name, hex(&envelope))], payload).into_response());
        }
        if tokio::time::timeout_at(deadline, arrived).await.is_err() {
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
    let key = read_key(&headers)?;
    let work = move |store: &mut Store| store.confirm(&queue, &key, &envelope, today());
    relay.store(work).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a queue that its owner no longer needs.
async fn remove(
    State(relay): State<Relay>,
    Path(queue): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let (queue, key) = (parse_id(&queue)?, read_key(&headers)?);
    let work = move |store: &mut Store| store.delete(&queue, &key, today());
    relay.store(work).await?;
    // Whoever is waiting on it looks again and finds nothing.
    relay.waiting.wake(&queue);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_kept_about_those_who_stopped_waiting() {
        let waiting = Waiting::default();
        let (first, second) = (waiting.join([1; 16]), waiting.join([1; 16]));
        drop(first);
        assert_eq!(lock(&waiting.0).len(), 1);
        drop(second);
        assert!(lock(&waiting.0).is_empty());
    }
}
